# 0003. macOS builds locally as universal. Windows releases are smoke-run in CI

Date: 2026-12-18. Status: accepted.

| | |
| --- | --- |
| Problem | this account's runners refuse macOS jobs. An ARM-only build ships Intel users a helper that cannot start. Nothing local runs Windows |
| Decision | build macOS with `app/scripts/build-macos.sh` (both slices joined). Run `windows-smoke` on each release |
| Release is complete when | the macOS files are attached and the Windows run passes |
| Signing | wired, inactive until certificates exist ([maintaining.md](../maintaining.md)) |
