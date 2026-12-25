# Windows x64 distribution

The [distribution workflow](../.github/workflows/windows-release.yml) runs on pull requests to main and on manual dispatch. It never publishes a release. It builds the Tauri frontend and Rust executable from locked dependencies and packages a current-user NSIS installer and portable ZIP.

The workflow checks version consistency, Rust licenses, bundled notices, architecture, icons, embedded frontend files, installer hooks, ZIP contents and checksums. A fresh Windows runner exercises installation, upgrade, removal and the extracted app. The installer test expects a disposable account and must never be pointed at an existing user profile.

Release assets use `StackRinse-v<version>-Windows-x64-Portable.zip`, `StackRinse-v<version>-Windows-x64-Setup.exe` and `SHA256SUMS.txt`. Compare checksums before installing. Both packages use the same application ID and user data. Portable extraction does not move settings or history.

The beta is unsigned. Signing, automatic installation, package-manager publication and native Linux or macOS release bundles are outside this Windows delivery. Maintainers review the draft and publish manually.
