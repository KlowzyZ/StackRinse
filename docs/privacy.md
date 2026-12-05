# Privacy and diagnostics

StackRinse performs project scans and storage analysis locally. Saved settings can include folder paths, workspace names, profile scope and directory identity, exclusions and protection preferences. Saved history can contain paths and observations. The separate Recovery Center reads the existing local operation journal. Alerts are visible inside the workbench and use those local records.

Project, Developer Storage, drive and container observations retain their own accounting boundaries. The opt-in Linux Docker integration makes a bounded read-only request to a qualified local engine. Container observations are session-only by default. The desktop app has no telemetry or upload flow.

Inventory export requires a user action and may include absolute paths and project names. A general diagnostic export is deferred until its payload can be bounded, previewed and tested for path, credential and environment redaction. Issue reports can include the app version, OS and a disposable sample. Review any inventory or screenshots for personal paths before sharing.

[Safety](safety.md) · [Automation](automation.md) · [Container endpoint policy](container-storage.md)
