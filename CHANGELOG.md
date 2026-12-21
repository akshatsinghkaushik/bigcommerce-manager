# Changelog

Notable changes, newest first. Format loosely follows
[Keep a Changelog](https://keepachangelog.com/); versions are git tags.

## [Unreleased]

Desktop app:

- Settings is one dialog with four sections: Store (address and one-time
  sign-in), Model, Updates and Dependencies. The title bar no longer holds
  buttons and drags the window.
- Six models can be chosen in Settings, with size, licence and whether the app's
  chat tests have passed. The window shows the model in use and whether it is
  loaded.
- Downloads, installs, model starts and updates are listed under Operations with
  progress, speed, time left and a log for each. A finished operation is
  announced, and a failed one stays on screen with its reason.
- On macOS an update replaces the app where it is and restarts it. It is offered
  only when the release is newer than the installed version.
- Installing the llama.cpp server downloads and unpacks it. The old dialog
  asked you to unpack it yourself, and its install button answered "unknown
  dependency llama-server".
- The "Download llama-server" button downloaded the model file instead of the
  server.
- The server is taken from llama.cpp's build releases, which the "latest" release
  no longer points to.
- ffmpeg is a listed dependency and is installed through Homebrew, winget or
  scoop when missing. The app also finds tools in the Homebrew folders, so a
  run's video is built in the app.
- The manager binary that ships inside the app is copied to the data directory
  on every start and is the one the app runs.
- The live view links to the run's report, video and folder once a run has
  finished.
- The window has a test that runs in a browser on fixed data.

Documentation:

- The README describes the desktop app, which had no section of its own, and
  lists four tools it had left out.
- `scripts/check-docs.py` fails when a tool, a command or a link in the docs
  does not exist. The commit hook and a new CI workflow run it.
- `AGENTS.md` opens with the steps to finish a change, and states that the app
  performs any step it can instead of asking the user.

- One source of truth for agent instructions and skills, with generated
  per-client copies and a pre-commit hook that keeps them in sync.
- A changelog and a decision log, so changes and the reasoning behind them are
  recorded as the project moves.

## [0.1.4] - 2026-12-18

- macOS downloads are universal (Intel and Apple Silicon in one app); the
  bundled manager is universal too.
- File inputs and range sliders are no longer described as text boxes, and the
  control classifiers have tests that need no browser.

## [0.1.3] - 2026-12-18

- The chat input has an accessible label instead of relying on its placeholder.
- A manual Windows smoke workflow installs the published release on a runner
  and fails if the app exits within twenty seconds.

## [0.1.2] - 2026-12-17

- Editing a field by reference works: the resolver returns the element's frame
  and path, and typing focuses the element before inserting text.
- Typing into a button, link, select, disabled field or picker is refused with
  the label to use instead.
- Refs are pinned to the page they were scanned from; navigating, re-rendering
  or resuming from another run invalidates them (`stale_ref`).
- The chat agent no longer repeats a call that just failed, and always reads the
  result before answering.
- The default model is Qwen2.5 7B Instruct Q4_K_M; the 3B repeated failing calls
  and narrated work it had not done.

## [0.1.1] - 2026-12-17

- The first release with real bundles on each platform: Linux deb and AppImage,
  Windows msi and installer.

## [0.1.0] - 2026-12-17
