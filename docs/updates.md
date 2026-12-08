# Release checks and updates

Open **Settings → About StackRinse** to see the installed version, choose a release channel or open the official GitHub releases page. **Check for releases** runs only on request. Stable is the default, including on upgraded installations. Select **Stable and prereleases** to consider preview builds. Changing the channel does not run a check. Stable leaves the shared settings file in the prior format. Selecting it again removes the prerelease opt-in field, which older builds may not recognize.

## Release discovery

The native host queries the public releases API for `KlowzyZ/StackRinse` over HTTPS. It uses a fixed URL and bundled WebPKI roots, refuses redirects and environment proxies, limits headers to 32 KiB and the response body to 1 MiB, and sets four-second connection and eight-second request budgets. It reads the first 50 releases and caches the last successful channel result in process for five minutes. Offline, restricted-network and rate-limit errors leave startup and scanning available.

The request carries a generic StackRinse user agent, standard API headers and the requesting network address visible to GitHub. It includes no credentials, local identifiers, paths or inventories. The channel preference is used locally. There is no background or startup network check.

Release selection requires a published entry, a strict SemVer tag with the standard `v` prefix and a matching maturity flag. Windows x64 requires a single, nonempty uploaded asset named `StackRinse-v<version>-Windows-x64-Portable.zip`. Other targets show package discovery as unavailable and can still open the official release page. Drafts, incompatible releases and ambiguous assets are excluded. Earlier versions are shown only for context. Notes are a bounded plain-text excerpt. The native host supplies the release page address and accepts no URL from the renderer.

## Installation and signing

This interface provides release discovery and an official release-page action. Package download, update verification and installation are unavailable in the app. HTTPS authenticates communication with GitHub. SHA-256 identifies package bytes and is useful for corruption and artifact checks.

A future installer needs an authenticated artifact manifest binding channel, version, platform, architecture and package bytes, and independent operating-system trust as appropriate. The Tauri updater is the preferred candidate after qualification. It verifies signed update artifacts against a public key embedded in the app and supports platform installer formats. Keep updater signing keys in maintainer-controlled release infrastructure with documented rotation and recovery. Use separate disposable keys for verification and exclude their public keys from production builds. Windows Authenticode and macOS Developer ID signing and notarization are separate steps with their own credentials. Linux distribution signing depends on the selected format and repository. [Tauri updater signing](https://v2.tauri.app/plugin/updater/)

Before enabling installation, verify signed metadata and payloads, rollback protection, trusted origins and redirects, bounded streaming and cancellation, modified and interrupted downloads, confirmation, upgrade rollback and data preservation. Portable ZIP replacement requires its own safely tested lifecycle. Review release workflow permissions and tag provenance before connecting signing credentials. The current public alpha and internal preview retain their existing distribution paths.

## Stage 9 verification fixture

CI uses the locked Tauri CLI signer with disposable keys and verifies the signatures separately with the Minisign verifier. It binds the artifact digest and byte length to signed version, architecture and channel metadata. A loopback-only HTTP fixture serves inert bytes for signature, downgrade, channel and architecture rejection, redirect refusal, response limits, cancellation, interruptions and timeouts. The fixture never launches the payload. It contributes no updater plugin, public key, URL, or installation command to production. Production publisher signing, operating-system signing and actual install failure and rollback still need separate qualification. [Verification run](https://github.com/KlowzyZ/StackRinse/actions/runs/47940021829)

[Distribution qualification](distribution.md) · [Privacy](privacy.md)
