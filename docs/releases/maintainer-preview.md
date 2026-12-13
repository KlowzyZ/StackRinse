# StackRinse v0.3.0-alpha.1 maintainer preview

This private Windows x64 preview supports scanning, inspection and dry-run review. The build keeps cleanup, quarantine, restoration, permanent removal and automatic update installation unavailable. It requires WebView2 Evergreen on x64 Windows 10 or 11. The executable and the per-user NSIS installer are unsigned.

- Compare both files with `SHA256SUMS.txt` using `Get-FileHash -Algorithm SHA256`. Check the source commit in `BUILD.txt`.
- Extract the portable ZIP to a writable folder and open `StackRinse.exe`. Install the NSIS package separately and check its Start Menu shortcut. Both builds use the same application ID and user data directories.
- Test first launch, light and dark appearance, keyboard focus and a compact window. Open New scan and try Drives, Folders, All Drives and Saved Workspaces. Review the explicit drive and folder scope before scanning.
- Run a small scan, then cancel a separate scan. Check that incomplete results and protected paths are explained. Inspect logical bytes, volume space, project details and rebuild evidence.
- Open Developer Storage, Insights and History. Compare compatible snapshots and export one JSON and one CSV inventory. Confirm the review selection can be cleared and that the dry run leaves files in place.
- Try a manual profile and a foreground schedule on a disposable folder. Open Recovery Center, Settings and the diagnostics preview. Cancel the native Save dialog once and confirm local export with a second attempt.
- Exit and reopen the application. Check that settings, workspaces and history persist. Uninstall the installed copy and confirm your per-user data stays available to the portable app.

Use [the repository issue tracker](https://github.com/KlowzyZ/StackRinse/issues) for reports. Include the build commit and a short description. Review any diagnostic export before sharing it.

## Cleanup coverage considered for this preview

- **Python.** CPython 3.12.14 in a disposable local project emitted header flags `0`, `3`, and `1` for timestamp, checked-hash, and unchecked-hash bytecode respectively. The existing Windows contract covers byte-for-byte reproducible, checked-hash files from CPython 3.12.10. A conventional import cache or timestamp header cannot establish that same contract.
- **Rust.** An offline Cargo build in a disposable project produced a binary and a file written by its build script under `target`. A separate authored sentinel could coexist in that tree. A build directory label cannot establish ownership of all of its contents. Execution remains unavailable for Rust output.
- **JavaScript.** Vite 6.4.6 generated an optimized React module, source map, and optimizer metadata in a disposable `node_modules/.vite` tree. A conventional cache name cannot establish a particular producer's writer ownership. Execution remains unavailable for Vite and other JavaScript caches.
