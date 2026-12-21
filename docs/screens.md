# Building screens in Shrapnel

A screen is a function of workspace state. It reads rows and describes what a person can see or do. Actions perform the changes. The same interpreter evaluates the screen for a browser and a text agent.

For a public screen with a finite tree of button outcomes, the [page compiler](syntax.md#a-page-with-a-greeting) emits HTML that works with scripts disabled. See the [checkout example](https://shrapnel-lang.pages.dev/example/).

For a recorded workflow or a live code editor, [declare browser controls](browser.md) and run `site`. The compiler adds the selected controls, a shared browser bridge and an offline download to the screen. See the [interactive lab](https://shrapnel-lang.pages.dev/lab/). Both targets support `nav`, `section`, `footer`, `link`, `image`, text and facts. The rest of this guide covers the interactive player.

In a page, `link "Replay" to "#replay"` targets `section "replay" { ... }` in the same checkpoint. Each name starts with an ASCII letter and may also contain digits, underscores or hyphens. The compiler reserves the `step-` prefix for navigation between checkpoints. Page export checks every reachable branch for missing targets and duplicate names. Use `code raw "fn example() { ... }"` to show literal braces. The renderer escapes that text as usual.

Use `link "Code" external "https://github.com/joshcirre/shrapnel"` for an explicit external link in a page. Only literal HTTPS destinations with a host and a simple path are allowed. Keep assets local. Use `audience online` around navigation that cannot work offline.

Open [the rollout planner](../tests/fixtures/rollout.shr) for a small application with two independent controls. You can run it without Fire Drill.

```sh
./frag --app tests/fixtures/rollout.shr check
./frag --app tests/fixtures/rollout.shr pack --serve --port 7319
```

Open [the planner](http://127.0.0.1:7319). Change the traffic for Search, change Checkout, then revisit the first checkpoint. The same choices work from another terminal with `./frag --app tests/fixtures/rollout.shr play --brief 2 5`.

## A complete tiny program

Save this as `counter.shr`. It takes two decisions to reach the goal.

```text
workspace Counter {
  table totals { id: Int, count: Int }

  expose web, cli, agent
  action add(id: Int) needs totals.write {
    let total = totals.get(id)
    require total.count < 2 else "Already complete"
    totals.update(id, count: total.count + 1)
  }

  component Count(id: Int) needs totals.read {
    let total = totals.get(id)
    panel {
      metric "Count" total.count at revision(total)
      if total.count < 2 {
        button "Add one" -> add(id)
      }
    }
  }

  example "Two clicks" {
    add(1)
    add(1)
    expect "Count" == 2
  }

  screen "Counter" needs totals.read {
    header { title "Count to two" }
    Count(1)
  }
}
```

Put this in `counter.seed.json` beside the program.

```json
{"totals":[{"id":1,"count":0}]}
```

```sh
./frag --app counter.shr check
./frag --app counter.shr play --brief 1 1
./frag --app counter.shr pack --out target/counter.html
```

`check` verifies types, renders the first screen and tests each example against the seed. Change the expected count to `3` to see the failed check. `pack` performs the same checks before writing the page. With the examples intact, open `target/counter.html`. Click twice, then click the count. You will see the state before the last increment.

## The screen vocabulary

A workspace can have one `screen` and any number of components. Declare a component before calling it. Write typed parameters in parentheses. Call a component by name, such as `Count(1)`. An imported module can contain components too. [All three drills share headings and outcome counters](../tests/fixtures/fire-drill/drill.shr).

Use names when several arguments look alike. `post(id: 63, accounts: 2, minutes: 10, message: "Checking exports.")` makes the three numbers unambiguous. Calls to user-defined functions, components, effects and actions can use all named or all positional arguments. With names, every parameter appears once, in any order. Arguments are evaluated in declaration order. Adding names or rearranging named arguments preserves the program fingerprint.

| Form | Meaning |
| --- | --- |
| `header { … }` | Page introduction. A leading header appears above the checkpoint trail. |
| `stack { … }`, `row { … }` | Vertical or wrapping horizontal children |
| `split { … }`, `grid { … }` | Two responsive columns or a grid of small items |
| `panel { … }`, `notice { … }` | A section or an inline message |
| `title`, `heading`, `label`, `text`, `caption`, `badge`, `code` | A text expression with a semantic role |
| `rule` | Divider |
| `fact "Order" "#{order.id}"` | Two text expressions giving a name and a value |
| `metric "Count" total.count at revision(total)` | A unique metric name, integer value and optional link to a row revision |
| `bar "Request" from 8 to 45 of 3000 unit "ms"` | An interval with integer bounds and optional unit |
| `button "Check" detail "Read both receipts" -> receipts()` | A visible action with typed, prebound arguments. The detail is optional. |
| `form "Save" -> update { bind id = row.id field note "Note" }` | A fixed argument and an editable input. The action supplies the input type. |

For a tone, append `tone good`, `tone warning`, `tone danger`, `tone muted`, `tone accent` or `tone normal`. Place a group tone before its opening brace. Bars require `0 <= from <= to <= of` and a positive total. The renderer marks short nonzero intervals with a minimum width. Exact values appear alongside the bar.

Use `let`, `if`, `else if`, `else` and `for … in` in screens, components and actions. Boolean expressions short circuit. `not` binds most tightly, then addition and subtraction, ordered comparisons, equality, `and` and `or`. Parentheses make a compound condition easy to scan.

Screens and components may request table reads only. The compiler checks transitive permissions, field names, conditions, metric types, component arguments, exposed actions and bound inputs. A button or form targets an action exposed to `web`. Add `cli` and `agent` for the same interactive paths there. Waiting workflows belong to the [SQLite host](workflows.md). Every possible submission must identify one distinct choice.

## Read a table

The [impact report](../tests/fixtures/fire-drill/impact.shr) asks how many customers saw an export failure. A row represents one account and its event count.

```text
let events = sources.sum(events)
let actual = sources.count(customer: true)
for source in sources {
  fact source.name "{source.events} events"
}
```

`sources.count()` counts all rows. Supply one named field and a value to count exact matches. `sum` takes an integer column. An empty table returns zero for either aggregate. A table loop visits a snapshot in ascending ID order. Each loop variable supports `revision` just like a row captured by `get`.

These expressions also work in actions and workflows. A scan depends on every row, even if a filter excludes it. A pending SQLite proposal records both the observed versions and the original table size. A newly inserted account invalidates a decision about the previous set. For a decision that only concerns one account, prefer `get(id)`.

## Share a form with an agent

The action `post(id: Int, accounts: Int, minutes: Int, message: Text)` defines the contract once. Here is the form from the impact drill.

```text
form "Post simulated update" -> post {
  bind id = incident
  field accounts "Customer accounts affected"
  field minutes "Minutes until your next update"
  field message "Message to support"
}
```

Each argument appears exactly once. `bind` evaluates an expression in the current screen. `field` requests an editable value. An optional `default` can be a typed expression. The compact agent view lists editable names, labels, types and suggestions. Shrapnel checks them, merges the bound values, and runs the action’s `require` guards. Errors leave the checkpoint unchanged. The browser keeps your entries while you correct them. It also keeps what you typed in other forms when you press a button. If a form is about the row somebody has open, `bind` that row’s ID. Otherwise the text for one row is still there when they open the next. Rewind to a form to edit a prior answer on a fork.

| Shrapnel parameter | Browser control | Agent value |
| --- | --- | --- |
| `Int` | Whole number input | JSON safe integer |
| `Text` | Multiline text | Nonblank string |
| `Bool` | Yes or No | JSON `true` or `false` |
| Declared enum | Select menu | An exact string from `options` |

Boolean and enum menus start unanswered unless the program supplies a default. The host checks incoming values against the declared type. Keep revisions, vectors and structs in `bind`.

```sh
./frag --app tests/fixtures/fire-drill/impact.shr play --agent --brief 1
./frag --app tests/fixtures/fire-drill/impact.shr play --agent --brief 1 \
  '1={"accounts":2,"minutes":10,"message":"Two accounts affected. Checking recovery."}'
```

Each numbered choice can carry a separate submission. In [Triage](../src/templates/inbox.shr) the first form disappears after assignment. The remaining ticket becomes choice 1. Each submission below binds a different record.

```sh
./frag --app src/templates/inbox.shr play --agent --brief \
  '1={"team":"Payments","urgent":false}' \
  '1={"team":"Identity","urgent":true}'
```

Use `--save` and `--from` to continue from another process. The journal records the complete typed action, including the fixed record ID. A named invocation must match that ID exactly. A run can carry your text in a file or a link. Keep sensitive information out of it.

## What makes the same screen useful to an agent

For typed values an agent can process directly, declare a struct and add `evidence Account { name: source.account, failures: source.failures, customer: source.customer }` to a screen or component. The agent gets a `facts.Account` array in display order. See [the trial guide](trials.md#make-another-app-testable) for a complete example.

Every button and form creates a choice. Pressing `2` selects the second choice when it is a button. Keyboard shortcuts pause while you type, and stay off until you click somewhere else, press Tab or press Escape. The runtime resolves a choice immediately to its action and typed arguments. A saved history will never reinterpret the number on a different screen. A text agent receives the visible copy, timing intervals, labeled choices, outcomes, prior decisions and links to earlier checkpoints. It receives no layout instructions in `--brief` mode.

The player filters choices by channel and grants at each step. The full development CLI also has authoring tools like `state`, `call` and `tools`. Those expose lower-level workspace data and actions. Give an evaluated agent the player interface only. Treat button labels, details, bound arguments and anything you render as visible information.

## What a revision means

`let delivery = mail.get(id)` captures a snapshot. `revision(delivery)` is a `Revision` identifying the write that produced that snapshot. You can store it, compare it for equality, or link to it from a metric. The compiler rejects using a row ID as a revision or doing arithmetic on one. A revision has meaning within its own history. It is neither a timestamp nor proof of permission.

[Checkout](../tests/fixtures/fire-drill/checkout.shr) saves the mail revision when each draft is created. An intervening send changes one of the two. The review action can check each draft separately.

```text
let current = revision(delivery) == draft.based_on
if which == Delivery.All or (which == Delivery.Unchanged and current) {
  mail.update(id, sent: delivery.sent + 1)
}
```

`metric "Count" total.count at revision(total)` lets an author identify the relevant write. The player maps the cited revision to the checkpoint **before** that write. The starting seed has no prior action. For a count from several rows, choose a specific row to explain and describe that choice. The runtime cannot infer a root cause from a number.

## Turn a teaching example into a test

An `example` is a typed path followed by expected final metrics. Arguments can use literals, enums, structs and pure functions. The path must use visible web choices and reach a screen with no remaining decisions. Unknown labels, missing actions, unfinished paths and wrong counts fail the build. Shrapnel packages successful examples as replayable comparison runs. Changing just an example or a comment preserves the run fingerprint.

## Review the same proposal together

Use `audience agent { ... }` and `audience web { ... }` for role-specific screen fragments. Declare the action with `proposal` to require a second participant's approval. In a shared room a human can change the evidence while the draft is pending. See [the live drill](../tests/fixtures/fire-drill/live.shr) and [the review protocol](sessions.md). Run it with `./frag --app tests/fixtures/fire-drill/live.shr serve --demo`.

## What the experiment still needs

- **Richer inputs.** Forms handle integers and text. Typed enum choices, dates and multiple editable rows would help responders assemble a plan from several findings.
- **Larger tables.** Scans are deliberately conservative. Pagination, joins and finer-grained dependency checks would help real inboxes.
- **Long histories.** The current player replays a small run from its seed. It limits runs to 128 decisions and 256 KiB of compact JSON. Larger apps need snapshots and versioned migrations.

The shared host uses session-wide roles. Independently managed teams would need per-room access control, retention and a migration policy.
