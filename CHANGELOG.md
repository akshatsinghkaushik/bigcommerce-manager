# Changelog

Notable changes, newest first. Format loosely follows
[Keep a Changelog](https://keepachangelog.com/); versions are git tags.

## [Unreleased]

- **Every push runs the code review gate once the repository hooks are
  installed.** A pre-push hook runs the docs, changelog and test checks plus a
  CodeRabbit review of the outgoing changes, and refuses the push while a
  finding at minor or above is open; this is contributor tooling, so nothing
  changes in the app. (no visible change)

- **Ollama Cloud models whose tool support is unknown are disabled.** A cloud
  model is only selectable when its capabilities say it can call tools, and the
  row explains why when they do not.
  ![Ollama models with an unknown-tool cloud model disabled](docs/media/changelog/ollama.gif)

- **Fixes from the whole-app CodeRabbit review.** The manager, the app, the
  scripts and the docs now handle browser and model timeouts, stale shadow
  refs, exact reverts and confirmations, network auditing, safe downloads and
  report exit codes as the review required. (no visible change)

- **Ollama models work alongside llama.cpp.** Settings lists the models already
  set up in Ollama on this computer, and the models on Ollama Cloud once a key
  is saved. Picking one uses it for chat without downloading or loading
  anything; a local model that cannot call tools is shown and disabled.
  ![Ollama models on this computer and in the cloud](docs/media/changelog/ollama.gif)

- **The run opens inside the window.** The right pane has Live, Report, Video,
  Run log and Assets tabs, so the HTML report, markdown report, recording,
  every action and every generated file are readable without leaving the app.
  Images and videos open in a preview, and text assets show their contents.
  ![Report, run log, assets and the asset preview](docs/media/changelog/viewer.gif)

- **The MCP tour GIF has no blank band.** Its frame now follows the page
  screenshot's shape, and the sample recorder waits for the page content
  instead of cutting the loading spinner.
  ![The MCP tour without a blank band](docs/media/changelog/mcp-tour.gif)

- **Every model on offer does every operation.** Each one is run through each
  operation 15 times against a local copy of the control panel, with every
  change reverted afterwards. The app now fills in what small models leave out
  and reads the list for them when they do not. Granite 4.1 3B joins the list.
  ![Choosing a model](docs/media/changelog/models.gif)

- **Attaching a file works on every model.** A request that only attaches a file
  touches no other control, and the app attaches it if the model does not. (no
  visible change beyond the reply)

- **A question about the page stays on it.** "What are the names in this list?"
  can only read, so the model cannot wander to another list and answer from that.
  (no visible change)

- **Model rows carry no test labels.** They show size and licence, since all of
  them have to pass the same tests.
  ![Choosing a model](docs/media/changelog/models.gif)

- **The title bar lines up with the window buttons.** On macOS it is now 28px,
  so the logo and name sit level with the close and minimise buttons.
  ![The window with its title bar](docs/media/changelog/app-tour.gif)

- **The README shows the app and the MCP server.** A GIF of each is at the top,
  and the text is much shorter.
  ![The app on fixed data](docs/media/changelog/app-tour.gif)
  ![An agent's tool calls beside the pages they open](docs/media/changelog/mcp-tour.gif)

- **Docs are tables, diagrams and GIFs.** The long paragraphs are gone, and the
  docs skill asks for this shape from now on. (no visible change in the app)

- **Chats.** The left side now lists chats, and each keeps its own messages and
  actions, so switching chat changes the action log and its count. A plus button
  by the chat title, and one in the list, start a new chat.
  ![Starting a chat and going back to an earlier one](docs/media/changelog/chats.gif)

- **Operations are now Notifications.** They moved from the left side to a
  dropdown beside Settings, and finished ones can be dismissed.
  ![Reading and dismissing a notification](docs/media/changelog/notifications.gif)

- **State colours.** Active, connected and done are blue-violet. Signed out, not
  loaded and not set up are grey. Failures stay red.
  ![The window with the state colours](docs/media/changelog/app-tour.gif)

- **The agent checks itself on risky calls.** It cannot click to undo something,
  revert without being asked, or click a delete or publish button before you
  agree. It only sees the current chat's actions as ones it can undo.
  (no visible change)

## [0.3.1] - 2026-12-22

- **The store, connection and model moved to a status bar.** They sit at the
  bottom of the window as plain text, without pill borders, and the title bar
  holds only the logo and name.
  ![The window with its status bar](docs/media/changelog/app-tour.gif)

## [0.3.0] - 2026-12-22

- **The app has the B2B Edition look.** The icon, the title bar logo and the
  colours now use the dark version of the B2B Edition mark: a blue to teal
  gradient on near black, with blue buttons. Warnings stay amber.
  ![The app in the new colours](docs/media/changelog/app-tour.gif)

- **The run report matches the app.** `report.html` is dark, carries the logo and
  uses the same colours. It no longer switches to a light page.
  ![A run report in the new colours](docs/media/changelog/report-theme.gif)

- **Action times read correctly.** Any action over a second showed ten times its
  real time, so 7.1 seconds read as `71s`. Times now show as `7.1s`.
  ![Actions listed with their times while the agent works](docs/media/changelog/agent-trail.gif)

## [0.2.1] - 2026-12-22

- **The app says whether it is signed in.** The header showed `Manager not
  connected` to everyone, signed in or not, because it looked for an answer the
  manager never gives. It now checks the sign-in itself, shows `Connected`,
  `Signed out` or `Not set up`, and offers the sign-in when that is the next
  step.
  ![A signed-out store being signed in](docs/media/changelog/signed-out.gif)

## [0.2.0] - 2026-12-22

### Putting actions back

- **Put a typed value back.** Text typed into a field can be put back from the
  action's entry under Actions. The entry shows the action, then says the text
  was put back, and offers to apply it again. The same works for a checkbox, a
  select choice, a group of checkboxes and a move to another page.
  ![Putting a typed value back in the app](docs/media/changelog/put-an-action-back.gif)

- **Put an action back from an agent, with `bc_revert`.** A new tool takes the
  action's number from the run's log and puts back what the action replaced. The
  clip shows a typed filter being put back on the store, then applied again.
  ![Putting a typed filter back on the store](docs/media/changelog/put-back-a-filter.gif)

- **A put back can be put back.** Each put back is an action with its own
  number and its own record, so putting it back applies the original action
  again. Only the newest action in that line can be acted on. An older one is
  refused and told which action to use. (Shown in both clips above.)

- **A click says it cannot be put back.** A click, a key press and a file upload
  may have saved, sent or deleted something, so their entries say it cannot be
  undone from here. An entry for a read says there is nothing to undo.
  (Shown in the first clip.)

- **The window asks before reopening a page.** Putting back an action that
  happened on another page reopens that page, which loses whatever was typed on
  the current page and not saved. (no visible change)

- **A put back does not undo a saved change.** It puts the old value back on the
  page. When Enter was pressed after typing, the entry warns that the change may
  have been saved. (no visible change)

- **A checkbox can be switched.** `bc_check` with no `checked` argument now
  switches the box to its other state. It used to clear the box every time.
  (no visible change)

- **The audit line records what an action replaced and what a revert undid.**
  Two fields, `undo` and `reverts`, are added to each line in `audit.jsonl`. A
  typed action also records the value it typed, which it did not before.
  (no visible change)

### Seeing what the agent does

- **Each action is listed while the agent works.** A message now shows a line
  for every action as it starts and ends, with the time it took, and a line that
  says when the model is choosing its next step. The time since the message is
  under the list.
  ![The agent's actions listed while it works](docs/media/changelog/agent-trail.gif)

- **A turn can be stopped.** The Send button becomes Stop while the agent works.
  It stops the agent after the action it is on now, and the actions that ran
  stay under Actions. (Shown in the clip above.)

- **Each action can be opened.** An entry under Actions opens to show its
  arguments, its result or error, and its number in the run. (Shown in the clip
  above.)

### The window

- **Settings is one dialog with four sections.** Store, Model, Updates and
  Dependencies replaced the two small dialogs. The title bar now holds only
  status and no buttons, and it moves the window when dragged.
  ![The settings dialog](docs/media/changelog/settings.gif)

- **A store can be set up in the app.** The Store section saves the store address
  and opens a window to sign in once. Until then the chat says that no store is
  set.
  ![Setting up a store in the app](docs/media/changelog/store-setup.gif)

- **Operations list what the app does on its own.** Downloads, installs, model
  starts and updates appear with their progress, and a finished one is reported.
  A failed one stays on screen with its reason and a link to its log.
  ![A download in progress under Operations](docs/media/changelog/operations.gif)

- **Six models can be chosen.** Each row shows the model's size, licence and
  how it did in the app's chat tests. The title bar names the model in use and
  says whether it is loaded. Qwen3.5 4B, Ministral 3 3B and Qwen3.5 9B passed
  all four chat turns. The default, Qwen2.5 7B, passed three and picked the
  wrong action to put back.
  ![Choosing a model](docs/media/changelog/models.gif)

- **An update can be installed from the app.** On macOS the Updates section
  downloads the newest release, replaces the app where it is and restarts it.
  It is offered only when the release is newer than the installed version.
  ![An update being installed](docs/media/changelog/update.gif)

- **Dependencies are listed with the action for each.** Chrome, ffmpeg and the
  llama.cpp server are checked on the computer. The app installs what it can.
  ![Installing a dependency and seeing it fail with its reason](docs/media/changelog/dependencies.gif)

- **The llama.cpp server installs itself.** The install button downloads the
  server and unpacks it. Before, it answered "unknown dependency llama-server"
  and the model dialog asked you to unpack an archive. (Shown in the clip above.)

- **The server button no longer downloads the model.** "Download llama-server"
  saved the 4.7 GB model under the server's name. (no visible change)

- **The server comes from llama.cpp's build releases.** The release llama.cpp
  calls latest no longer holds the server. The app takes the newest build that
  does. (no visible change)

- **A run's video is built in the app.** ffmpeg is found in the Homebrew folder,
  which a desktop session leaves out, and is installed through Homebrew, winget
  or scoop when missing. Before, a run recorded in the app had no video.
  (no visible change)

- **The app runs the manager it shipped with.** The manager binary inside the
  app is copied to the app's data folder on every start, and that copy is the
  one the app runs. Before, the app could not find the manager inside itself.
  (no visible change)

- **The live view links to the run's report and video.** The links appear under
  the live view once a run has finished. (Shown in the agent clip above.)

- **The window has a test.** Thirteen checks run the built window in a browser on
  fixed data. (no visible change)

### Docs

- **The README describes the desktop app.** It had no section for the app and
  left out four tools. (no visible change)

- **Four recipes were added.** Setting checkboxes, turning the page of a list,
  clicking a point when a dialog has no element, and putting an action back.
  (Shown in the put back clip.)

- **Each changelog entry explains its change and shows it.** Entries are written
  one per change with a short explanation and a GIF, and other docs and GIFs are
  updated when a change makes them stale. The rule is the
  `changelog-and-gifs` skill. (no visible change)

- **Stale docs fail a commit and a CI run.** `scripts/check-docs.py` fails when
  a tool, a command or a link in the docs does not exist. The commit hook and a
  new CI workflow run it. (no visible change)

- **Agent instructions open with the steps to finish a change.** They also say
  that the app performs any step it can instead of asking the user.
  (no visible change)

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
