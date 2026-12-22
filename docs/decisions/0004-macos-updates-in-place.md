# 0004. macOS updates replace the app in place

Date: 2026-12-22. Status: accepted.

**Problem:** every new version meant downloading, unpacking and dragging the app
again. There is no Developer ID, so nothing can rely on a signature.

| Option | Rejected because |
| --- | --- |
| Run the dmg | needs a person in Finder |
| A separate updater helper | a second binary to sign and debug |
| Update only the manager | cannot change the window |

**Decision:** on macOS the app unpacks the release zip, moves itself aside, moves
the new bundle in (or restores the old one) and restarts. Windows and Linux keep
their installers, since a running program cannot be replaced there.

| Consequence | |
| --- | --- |
| No signature check | HTTPS to this repository is the only check |
| Folder must be writable | otherwise it stops and says to move the app |
| Every release needs the universal zip | or there is nothing to install |
| The old bundle is removed one start later | keep the previous zip if a release is risky |
