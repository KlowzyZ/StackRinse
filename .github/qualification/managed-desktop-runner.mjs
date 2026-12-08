import { strict as assert } from "node:assert";
import { writeFile } from "node:fs/promises";
import { join } from "node:path";

const [, , port, phase, evidence] = process.argv;
const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function until(probe, explanation) {
  for (let attempt = 0; attempt < 120; attempt++) {
    const result = await probe();
    if (result) return result;
    await delay(250);
  }
  throw new Error(explanation);
}

const target = await until(async () => {
  try {
    const response = await fetch(`http://127.0.0.1:${port}/json/list`, { signal: AbortSignal.timeout(2000) });
    return (await response.json()).find((entry) => entry.type === "page" && new URL(entry.url).origin === "http://tauri.localhost");
  } catch {
    return null;
  }
}, "Could not attach to the native StackRinse WebView2 renderer.");

const endpoint = new URL(target.webSocketDebuggerUrl);
assert(endpoint.protocol === "ws:" && endpoint.hostname === "127.0.0.1" && endpoint.port === port);
const socket = new WebSocket(endpoint);
await new Promise((resolve, reject) => {
  socket.addEventListener("open", resolve, { once: true });
  socket.addEventListener("error", reject, { once: true });
});
let sequence = 0;
const requests = new Map();
socket.addEventListener("message", ({ data }) => {
  const message = JSON.parse(data);
  const callback = requests.get(message.id);
  if (callback) callback(message);
});
function send(method, params = {}) {
  const id = ++sequence;
  return new Promise((resolve, reject) => {
    const timeout = setTimeout(() => { requests.delete(id); reject(new Error(`${method} timed out`)); }, 15_000);
    requests.set(id, (response) => {
      clearTimeout(timeout);
      requests.delete(id);
      if (response.error) reject(new Error(response.error.message));
      else resolve(response.result);
    });
    socket.send(JSON.stringify({ id, method, params }));
  });
}
async function evaluate(expression) {
  const response = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  if (response.exceptionDetails) throw new Error(response.exceptionDetails.exception?.description ?? response.exceptionDetails.text);
  return response.result.value;
}
async function click(label) {
  await until(() => evaluate(`Array.from(document.querySelectorAll("button")).some((node) => !node.disabled && node.textContent.trim() === ${JSON.stringify(label)})`),
    `Missing enabled '${label}' button.`);
  assert(await evaluate(`(() => {
    const button = Array.from(document.querySelectorAll("button")).find((node) => !node.disabled && node.textContent.trim() === ${JSON.stringify(label)});
    if (!button) return false;
    button.click();
    return true;
  })()`));
}
async function toggle(id) {
  assert(await evaluate(`(() => {
    const input = document.querySelector('[data-id="${id}"] input');
    if (!input || input.disabled) return false;
    input.click();
    return true;
  })()`), `Sample ${id} cannot be selected.`);
}
async function state(id, expected) {
  await until(async () => {
    const error = await evaluate('document.querySelector("[role=alert]")?.textContent');
    if (error) throw new Error(error);
    return evaluate(`document.querySelector('[data-id="${id}"]')?.dataset.state === ${JSON.stringify(expected)}`);
  }, `Sample ${id} did not reach ${expected}.`);
}
async function capture(name) {
  const { data } = await send("Page.captureScreenshot", { format: "png" });
  await writeFile(join(evidence, `${name}.png`), Buffer.from(data, "base64"), { flag: "wx" });
}
const journal = () => evaluate('window.__TAURI_INTERNALS__.invoke("managed_open")');

try {
  await click("Open registered workspace");
  await state(0, phase === "quarantine" ? "available" : phase === "recover" ? "quarantined" : "restored");
  if (phase === "quarantine") {
    await click("Scan managed artifacts");
    await until(() => evaluate('document.querySelector(\'[data-id="0"] input\')?.disabled === false'), "The registered inventory was not measured.");
    await toggle(0);
    await toggle(1);
    await click("Review quarantine");
    await until(() => evaluate('document.querySelector("[aria-label=\\"Confirm operation\\"]") !== null'), "No immutable cleanup review appeared.");
    await capture("01-cleanup-review");
    await click("Confirm quarantine");
    await state(0, "quarantined");
    await state(1, "quarantined");
    await click("Recovery Center");
    await capture("02-quarantined");
    const rows = await journal();
    assert(rows.every((item) => item.state === "quarantined" && item.steps.some(([step]) => step === "move_intent")));
    assert(rows.every((item) => item.observations[0].action === "quarantine"));
  } else if (phase === "recover") {
    await state(1, "quarantined");
    await click("Recovery Center");
    await toggle(0);
    await click("Review restore");
    await until(() => evaluate('document.querySelector("[aria-label=\\"Confirm operation\\"]") !== null'), "No restore review appeared.");
    await capture("03-restore-review");
    await click("Confirm restore");
    await state(0, "restored");
    await toggle(1);
    await click("Review permanently remove");
    await until(() => evaluate('document.querySelector("[aria-label=\\"Confirm operation\\"]") !== null'), "No irreversible review appeared.");
    await capture("04-removal-review");
    await click("Confirm permanently remove");
    await state(1, "removed");
    await capture("05-recovery-outcomes");
  } else if (phase === "verify") {
    await state(1, "removed");
    await click("Recovery Center");
    await click("Light theme");
    await capture("06-restart-light");
    const rows = await journal();
    assert.deepEqual(rows.map((item) => item.state), ["restored", "removed"]);
    const main = rows[1];
    const quarantine = main.observations.find((item) => item.action === "quarantine");
    const removal = main.observations.find((item) => item.action === "remove");
    assert(quarantine && removal && main.logicalBytes > 4_000_000 && main.allocatedBytes >= main.logicalBytes);
    assert(Math.abs(quarantine.freeAfter - quarantine.freeBefore) < 64 * 1024,
      "Same-volume quarantine changed free space beyond the fixture metadata tolerance.");
    assert(removal.freeAfter > removal.freeBefore, "No measured free-space gain after permanent removal.");
    await writeFile(join(evidence, "operation-records.json"), JSON.stringify(rows, null, 2) + "\n", { flag: "wx" });
    console.log(JSON.stringify(rows.map(({ id, state, logicalBytes, allocatedBytes, observations }) => ({ id, state, logicalBytes, allocatedBytes, observations }))));
  } else {
    throw new Error("Unknown native qualification phase.");
  }
} catch (error) {
  await capture(`error-${phase}`).catch(() => {});
  throw error;
} finally {
  socket.close();
}
