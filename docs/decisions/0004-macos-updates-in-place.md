# 0004. macOS updates replace the app in place

Date: 2026-12-22
Status: accepted

## Context

The app is a `.app` bundle. Until now the only way to move to a new version was
to download the zip, unpack it and drag it over the old one, or to mount the
dmg and do the same. That is the same work as installing the app, done again
for every release.

Three other routes were considered. Running the dmg's installer needs Finder
and a person at the screen. A helper process that waits for the app to quit and
then copies the bundle is a second binary to sign, ship and debug on each
platform. Shipping the manager alone as the updatable part, and leaving the
window as it was, cannot change the window at all, and most changes are to the
window.

The app is not signed and notarised, because there is no Developer ID for it.
That rules out anything that depends on a signature.

## Decision

On macOS the app replaces itself:

1. download the app zip from the release into a temporary folder;
2. unpack it and check that it holds an app bundle;
3. move the running app aside as `<name>.app.previous`;
4. move the new bundle into place, or move the old one back if that fails;
5. start a detached shell that opens the new app after two seconds, then exit.

The new app removes the `.previous` bundle when it starts. The manager binary
the app runs is copied out of the new bundle on that start, so the manager
moves to the new version with the app.

Windows and Linux keep the installer. A running Windows executable cannot be
replaced under itself, and the Linux packages are installed by the system's
package manager, so on those systems Settings opens the release page.

## Consequences

- A macOS user moves to a new version from Settings, with no download to find
  and no file to move.
- There is no signature to check the download against. HTTPS to this
  repository's release is the only check. When the app is signed, the installed
  bundle keeps that signature, because the zip is unpacked as it was built.
- The app has to sit in a folder the user can write to. When it is run from a
  read-only folder, the update stops before moving anything and says to move
  the app to Applications.
- Every macOS release needs the universal app zip attached, or the app has no
  download to install.
- The old bundle is removed one start later. A new build that starts and then
  crashes has already removed it. Keep the previous zip if a release needs to
  be tested first.
- `BCM_RELEASES_URL` and `BCM_INSTALL_UPDATE_AT_START` exist only to test this
  path against a local release. Neither is set in normal use.
