# Local diagnostics

In **Settings → About StackRinse**, select **Preview diagnostics** to see the exact JSON that would be written. **Save JSON…** opens the operating system's Save dialog. Cancel leaves the preview open and creates no file. Choose a new `.json` destination. The export is published atomically and refuses to replace an existing file. Sharing the saved file is a separate user action.

The format has 12 fixed fields. It identifies the format version, app version, operating system family, target architecture and webview family. It includes the supported location settings and history schema versions and five build capabilities: drive discovery, local Docker observation, foreground monitoring, published-package checks and automatic update installation.

The payload comes from build constants. Schema fields describe support in this build. They do not inspect a user's databases. Webview family describes the embedded runtime type. It does not query the installed build or patch version. No saved preferences, alerts, projects, paths, usernames, environment variables, repository URLs, credentials, logs or filesystem contents are read to build it. Report creation, preview and save make no network requests.

[Privacy](privacy.md) · [Safety](safety.md)
