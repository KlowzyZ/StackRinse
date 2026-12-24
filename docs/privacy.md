# Privacy and diagnostics

StackRinse performs project scans and storage analysis locally. Saved settings can include folder paths, workspace names, profile scope and directory identity, exclusions and protection preferences. Saved history can contain paths and observations. Cleanup appends paths, times, methods, logical sizes and results to cleanup-log.jsonl in local app data. The activity view reads up to 100 recent entries. Clearing scan history leaves this log in place.

Project, Developer Storage, drive and container observations retain their own accounting boundaries. The opt-in Linux Docker integration makes a bounded read-only request to a qualified local engine. Container observations are session-only by default. The desktop app has no telemetry or upload flow.

Inventory export requires a user action and may include absolute paths and project names. The separate diagnostics preview and export contain a fixed set of build and capability fields. They read no personal settings, inventories, files or environment variables. Review the preview before sharing a saved report. [Diagnostic fields](diagnostics.md)

Explicit release checks use anonymous HTTPS to the official public GitHub API. No local inventory, paths, project names, installation identifiers or authentication data are sent. The operating system opens the official release page only when requested. [Release check privacy and limits](updates.md)

[Safety](safety.md) · [Automation](automation.md) · [Container endpoint policy](container-storage.md)
