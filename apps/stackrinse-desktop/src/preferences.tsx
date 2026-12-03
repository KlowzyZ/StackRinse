import { useState } from "react";
import {
  Minus,
  Monitor,
  Moon,
  Sun,
  Shield,
  SlidersHorizontal,
} from "lucide-react";
import { version } from "../package.json";
import type { Settings } from "./model";

export function Preferences({
  settings,
  removeExclusion,
  openHistory,
  unprotect,
  save,
  busy,
}: {
  settings: Settings;
  removeExclusion: (path: string) => void;
  openHistory: () => void;
  unprotect: (s: string) => void;
  save: (appearance: Settings["appearance"], names: string[]) => Promise<boolean>;
  busy: boolean;
}) {
  const [draft, setDraft] = useState("");
  return (
    <div className="preferences">
      <section className="panel">
        <header className="sectionHead">
          <div>
            <SlidersHorizontal />
            Appearance
          </div>
        </header>
        <div className="themeChoices">
          {(["dark", "light", "system"] as const).map((s, i) => {
            const Icon = [Moon, Sun, Monitor][i]!;
            return (
              <button
                aria-pressed={settings.appearance === s}
                disabled={busy}
                key={s}
                onClick={() => save(s, settings.excludedNames)}
              >
                <Icon size={15} />
                {s}
              </button>
            );
          })}
        </div>
      </section>
      <section className="panel">
        <header className="sectionHead">
          <div>
            <Shield />
            Exclusions & protection
          </div>
        </header>
        <p className="prefHint">
          Skip directories by exact name on your next scan.
        </p>
        <form
          className="exclude"
          onSubmit={async (e) => {
            e.preventDefault();
            const name = draft.trim();
            if (name && !settings.excludedNames.includes(name)) {
              if (await save(settings.appearance, [...settings.excludedNames, name])) {
                setDraft("");
              }
            }
          }}
        >
          <input
            aria-label="Directory name to exclude"
            disabled={busy}
            placeholder="Directory name"
            required
            pattern={"[^/\\\\]+"}
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
          />
          <button disabled={busy || !draft.trim()}>Add exclusion</button>
        </form>
        {settings.excludedNames.map((s) => (
          <div key={s} className="prefRow">
            <code>{s}</code>
            <button
              disabled={busy}
              aria-label={"Remove exclusion " + s}
              onClick={() =>
                save(
                  settings.appearance,
                  settings.excludedNames.filter((v) => v !== s),
                )
              }
            >
              <Minus size={14} />
            </button>
          </div>
        ))}
        {(settings.excludedPaths ?? []).map((path) => (
          <div key={path} className="prefRow">
            <code>{path}</code>
            <button disabled={busy} aria-label={"Remove exclusion " + path} onClick={() => removeExclusion(path)}><Minus size={14} /></button>
          </div>
        ))}
        <p className="prefHint">
          <b>Project protection preferences</b>
        </p>
        {settings.protectedProjects.length ? (
          settings.protectedProjects.map((s) => (
            <div key={s} className="prefRow">
              <code>{s}</code>
              <button disabled={busy} onClick={() => unprotect(s)}>
                Remove preference
              </button>
            </div>
          ))
        ) : (
          <p className="prefHint">Protect a project from its detail view.</p>
        )}
      </section>
      <section className="panel">
        <header className="sectionHead"><div>Scan history</div><button onClick={openHistory}>Manage retention</button></header>
      </section>
      <section className="panel">
        <header className="sectionHead">
          <div>About StackRinse</div>
        </header>
        <div className="prefRow">
          <span>Clean builds. Keep code.</span>
          <span className="mono">{version} · MIT · by KLOWZY</span>
        </div>
        <p className="prefHint">
          Cleanup is limited to dry-run review in this build.
        </p>
      </section>
    </div>
  );
}
