import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [rustNotices, target] = process.argv.slice(2);
if (!rustNotices || !/^(x86_64-pc-windows-msvc|x86_64-unknown-linux-gnu|aarch64-apple-darwin|x86_64-apple-darwin)$/.test(target ?? "")) {
  throw new Error("Supply the Rust notices file and a supported target triple.");
}
const desktop = "apps/stackrinse-desktop";
const tauri = join(desktop, "src-tauri");
const read = (path) => JSON.parse(readFileSync(path, "utf8"));
const version = read(join(desktop, "package.json")).version;
const lock = read(join(desktop, "package-lock.json"));
const config = read(join(tauri, "tauri.conf.json"));
const git = (...args) => execFileSync("git", args, { encoding: "utf8" }).trim();
const commit = git("rev-parse", "HEAD");
const workspace = JSON.parse(execFileSync("cargo", ["metadata", "--locked", "--no-deps", "--format-version", "1"], { encoding: "utf8" }));
if (config.identifier !== "dev.klowzy.stackrinse" || config.version !== version || lock.version !== version
    || lock.packages[""].version !== version || workspace.packages.some((item) => item.version !== version)
    || (process.env.GITHUB_SHA && process.env.GITHUB_SHA !== commit)) {
  throw new Error("Version, application identity or checkout metadata does not match.");
}

const notices = [readFileSync(rustNotices, "utf8"), "Bundled SQLite is in the public domain. https://www.sqlite.org/copyright.html"];
for (const name of ["react", "react-dom", "scheduler", "lucide-react", "@tauri-apps/api",
  "@fontsource-variable/inter", "@fontsource/ibm-plex-mono", "tailwindcss"]) {
  const path = join(desktop, "node_modules", name);
  const manifest = read(join(path, "package.json"));
  const files = readdirSync(path, { withFileTypes: true })
    .filter((file) => file.isFile() && /^LICENSE/i.test(file.name)).map((file) => file.name).sort();
  if (!files.length) throw new Error("Missing frontend license for " + name);
  notices.push(name + " " + manifest.version + " · " + manifest.license,
    ...files.map((file) => readFileSync(join(path, file), "utf8")));
}
notices.push(readFileSync(".github/release/feather-license.txt", "utf8"));
const destination = join(tauri, "distribution");
mkdirSync(destination, { recursive: true });
writeFileSync(join(destination, "THIRD-PARTY-NOTICES.txt"), notices.join("\n\n"));
writeFileSync(join(destination, "BUILD.txt"), [
  "StackRinse " + version, "Source commit: " + commit, "Target: " + target,
  "Application ID: " + config.identifier,
  "Rust: " + execFileSync("rustc", ["--version"], { encoding: "utf8" }).trim(),
  "Node: " + process.version, "Build profile: Cargo release and embedded production frontend",
  "Distribution qualification only. Publisher signing and notarization have not been applied.",
].join("\n") + "\n");
