import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ExternalLink, FileJson, RefreshCw } from "lucide-react";
import { version } from "../package.json";

type ReleaseStatus = "unsupported" | "no_release" | "available" | "up_to_date" | "installed_ahead";
export type ReleaseCheck = {
  installed: string;
  status: ReleaseStatus;
  latest: { version: string; prerelease: boolean; notes: string } | null;
};

const statusMessage: Record<ReleaseStatus, string> = {
  unsupported: "Published package checks are available for Windows x64.",
  no_release: "There is no compatible release in this channel.",
  available: "A newer compatible release is available.",
  up_to_date: "You have the latest compatible release in this channel.",
  installed_ahead: "Your installed build is newer than the latest compatible public release.",
};

export function DistributionSettings({ native, busy, includePrerelease, saveChannel }: {
  native: boolean;
  busy: boolean;
  includePrerelease: boolean;
  saveChannel: (includePrerelease: boolean) => Promise<boolean>;
}) {
  const [release, setRelease] = useState<ReleaseCheck | null>(null);
  const [checking, setChecking] = useState(false);
  const [opening, setOpening] = useState(false);
  const [releaseError, setReleaseError] = useState("");
  const [preview, setPreview] = useState("");
  const [diagnosticsBusy, setDiagnosticsBusy] = useState(false);
  const [diagnosticsNotice, setDiagnosticsNotice] = useState("");
  const [diagnosticsError, setDiagnosticsError] = useState("");

  async function check() {
    setChecking(true);
    setReleaseError("");
    setRelease(null);
    try {
      setRelease(await invoke<ReleaseCheck>("check_for_updates"));
    } catch (error) {
      setReleaseError(String(error));
    } finally {
      setChecking(false);
    }
  }

  async function openReleases() {
    setOpening(true);
    setReleaseError("");
    try {
      await invoke("open_release_page");
    } catch (error) {
      setReleaseError(String(error));
    } finally {
      setOpening(false);
    }
  }

  async function diagnostic(save: boolean) {
    setDiagnosticsBusy(true);
    setDiagnosticsError("");
    setDiagnosticsNotice("");
    try {
      if (save) {
        const saved = await invoke<boolean>("export_diagnostics");
        setDiagnosticsNotice(saved ? "Diagnostic report saved." : "Save cancelled.");
      } else {
        setPreview(await invoke<string>("diagnostics_preview"));
      }
    } catch (error) {
      setDiagnosticsError(String(error));
    } finally {
      setDiagnosticsBusy(false);
    }
  }

  return <section className="panel" aria-labelledby="about-heading">
    <header className="sectionHead">
      <div><h2 id="about-heading">About StackRinse</h2></div>
      <span className="mono">{release?.installed ?? version} · MIT · by KLOWZY</span>
    </header>
    <div className="distributionPreferences">
      <section aria-labelledby="release-heading">
        <h3 id="release-heading">Updates</h3>
        <p>Release checks contact GitHub when you select Check for releases. Updates are manual through the official release page.</p>
        {native && <>
          <div className="distributionActions">
            <label>Release channel
              <select value={includePrerelease ? "prerelease" : "stable"} disabled={busy || checking} onChange={async (event) => {
                const include = event.target.value === "prerelease";
                if (await saveChannel(include)) { setRelease(null); setReleaseError(""); }
              }}>
                <option value="stable">Stable</option>
                <option value="prerelease">Stable and prereleases</option>
              </select>
            </label>
            <button disabled={busy || checking} onClick={() => void check()}><RefreshCw size={15} /> {checking ? "Checking GitHub…" : "Check for releases"}</button>
            <button className="linkBtn" disabled={opening} onClick={() => void openReleases()}>Official releases <ExternalLink size={14} /></button>
          </div>
          {releaseError && <p role="alert" className="distributionError">{releaseError}</p>}
          {release && <div className="releaseResult">
            <p role="status">{statusMessage[release.status]}</p>
            {release.latest && <>
              <p><strong>Version {release.latest.version}</strong> · {release.latest.prerelease ? "Prerelease" : "Stable"}</p>
              {release.latest.notes && <details><summary>Release notes excerpt</summary><p className="releaseNotes">{release.latest.notes}</p></details>}
            </>}
          </div>}
        </>}
      </section>
      {native && <section aria-labelledby="diagnostics-heading">
        <h3 id="diagnostics-heading">Diagnostics</h3>
        <p>Preview a report with the app version, platform, and supported features. The report stays on your device until you share it.</p>
        {!preview && <button disabled={diagnosticsBusy} onClick={() => void diagnostic(false)}><FileJson size={15} /> Preview diagnostics</button>}
        {preview && <>
          <pre aria-label="Diagnostic report preview" tabIndex={0}>{preview}</pre>
          <div className="distributionActions">
            <button disabled={diagnosticsBusy} onClick={() => void diagnostic(true)}>Save JSON…</button>
            <button className="linkBtn" disabled={diagnosticsBusy} onClick={() => { setPreview(""); setDiagnosticsNotice(""); }}>Close preview</button>
          </div>
        </>}
        {diagnosticsNotice && <p role="status">{diagnosticsNotice}</p>}
        {diagnosticsError && <p role="alert" className="distributionError">{diagnosticsError}</p>}
      </section>}
      <p>Cleanup moves confirmed items to the Recycle Bin or Trash.</p>
    </div>
  </section>;
}
