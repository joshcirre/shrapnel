# Fire Drill in a Mac window

The web player and this desktop example use the same three Shrapnel programs. [Checkout](../../apps/fire-drill/checkout.shr) decides which orders to retry and when a charge is duplicated. [The Swift host](FireDrill.swift) supplies a resizable window, system menus and file dialogs. WebKit runs the exported HTML and the Shrapnel interpreter. No localhost server is started.

## Build on Apple Silicon

Install the Xcode command line tools. From the repository root, use the alpha CLI to create a local app.

~~~sh
SHRAPNEL_DIST_BIN="$(command -v shrapnel)" ./examples/desktop/build.sh
open "target/desktop/Fire Drill.app"
~~~

If building from source, run `./frag dist` followed by `./examples/desktop/build.sh`. Supply a fresh output directory as the first argument for a second build. The script does not overwrite an existing app, invoke a Developer ID or submit anything to Apple.

The build runs an offscreen test in a temporary WebKit data store. It creates a duplicate charge, rewinds, chooses reconciliation, verifies the second run and reloads the window. You can repeat it with the following command.

~~~sh
"target/desktop/Fire Drill.app/Contents/MacOS/FireDrill" --check
~~~

## Try it

Choose the third response to the incident and send both drafts. One customer pays twice. Click the duplicate-charge metric to go back, check the provider receipts, reconcile by operation ID and send the unchanged drafts. Both customers now pay once. Compare the runs.

The app uses local WebKit storage just like the browser player. Export a copy before moving machines. A player's saved choices and an agent's `.shrun` investigation are separate formats. The app exposes no host shell or native credentials to the page. There is no automatic cloud sync.

This is an experimental Mac host for one example. The CLI can export any compatible screen to HTML. A general desktop packaging command, Windows and Linux window hosts, native widgets and desktop update delivery remain future work.
