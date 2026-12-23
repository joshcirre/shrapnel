# Building screens in Shrapnel

A screen is a function of workspace state. It reads rows and describes what a person can see or do. Actions perform the changes. The same interpreter evaluates the screen for a browser and a text agent.

For a public screen with a finite tree of button outcomes, the [page compiler](syntax.md#a-page-with-a-greeting) emits HTML that works with scripts disabled. See the [checkout example](https://shrapnel-lang.pages.dev/example/).

For a recorded workflow or a live code editor, [declare browser controls](browser.md) and run `site`. The compiler adds the selected controls, a shared browser bridge and an offline download to the screen. See the [interactive lab](https://shrapnel-lang.pages.dev/lab/). Both targets support `nav`, `section`, `footer`, `link`, `image`, text and facts. The rest of this guide covers the interactive player.

In a page, `link "Replay" to "#replay"` targets `section "replay":` in the same checkpoint. Each name starts with an ASCII letter and may also contain digits, underscores or hyphens. The compiler reserves the `step-` prefix for navigation between checkpoints. Page export checks every reachable branch for missing targets and duplicate names. Use `code raw "fn example() { ... }"` to show literal braces. The renderer escapes that text as usual.

Use `link "Code" external "https://github.com/joshcirre/shrapnel"` for an explicit external link in a page. Only literal HTTPS destinations with a host and a simple path are allowed. Keep assets local. An address with a value in it goes after `to`, as in `link "Order" to "https://example.com/orders/{order.id}"`, and can also start with `mailto:` or `tel:`. The values are encoded, so a row can't change where it leads. In the player and in a live session these open outside of the app, and a link to a path of the site is only text. Use `audience online` around navigation that cannot work offline.

Open [the rollout planner](../tests/fixtures/rollout.shr) for a small application with two independent controls. You can run it without Fire Drill.

```sh
./frag --app tests/fixtures/rollout.shr check
./frag --app tests/fixtures/rollout.shr pack --serve --port 7319
```

Open [the planner](http://127.0.0.1:7319). Change the traffic for Search, change Checkout, then revisit the first checkpoint. The same choices work from another terminal with `./frag --app tests/fixtures/rollout.shr play --brief 2 5`.

## A complete tiny program

Save this as `counter.shr`. It takes two decisions to reach the goal.

```shrapnel
app Counter

table totals { id: Int, count: Int }

pub(web, cli, agent) spark add(id: Int):
    needs totals.write
    let total = totals.get(id)
    require total.count < 2 else "Already complete"
    totals.update(id, count: total.count + 1)

component Count(id: Int):
    let total = totals.get(id)
    panel:
        metric "Count" total.count at revision(total)
        if total.count < 2:
            button "Add one" -> add(id)

example "Two clicks":
    add(1)
    add(1)
    expect "Count" == 2

page "Counter":
    header:
        title "Count to two"
    Count(1)
```

Put this in `counter.seed.json` beside the program.

```json
{"totals":[{"id":1,"count":0}]}
```

```sh
./frag check counter.shr
./frag --app counter.shr play --brief 1 1
./frag --app counter.shr pack --out target/counter.html
```

`check` verifies types, renders the first screen and tests each example against the seed. If something is wrong, it names every mistake that it can find in one go. Change the expected count to `3` to see the failed check. `pack` performs the same checks before writing the page. With the examples intact, open `target/counter.html`. Click twice, then click the count. You will see the state before the last increment.

## The screen vocabulary

A program can have one `page` and any number of components. Declare a component before calling it. Write typed parameters in parentheses. Call a component by name, such as `Count(1)`. An imported module can contain components too. [All three drills share headings and outcome counters](../tests/fixtures/fire-drill/drill.shr). Some of the older fixtures use [brace syntax](syntax.md#reading-older-programs), where a page is a `screen`.

Use names when several arguments look alike. `post(id: 63, accounts: 2, minutes: 10, message: "Checking exports.")` makes the three numbers unambiguous. Calls to user-defined functions, components, effects and actions can use all named or all positional arguments. With names, every parameter appears once, in any order. Arguments are evaluated in declaration order. Adding names or rearranging named arguments preserves the program fingerprint.

The [syntax guide](syntax.md#pages) lists every part and what can follow it. These are the ones you need most.

| Form | Meaning |
| --- | --- |
| `header:` | Page introduction. A leading header appears above the checkpoint trail. |
| `stack:`, `row:` | Vertical or wrapping horizontal children |
| `split:`, `grid:` | Two responsive columns or a grid of small items |
| `table "Order", "Amount":` with `row order.name, decimal(order.cents, 2)` inside | [Named columns](syntax.md#a-table-with-columns). Each row has a value for every column, and can end in a colon with its buttons below it. |
| `panel:`, `notice:` | A section or an inline message |
| `tabs:` with `tab "Open":` inside | One part at a time |
| `details "Change it":` | Parts that are folded until somebody opens them |
| `search "Find a ticket":` | A box that hides the parts inside that don't have the typed words. See [what it looks at](syntax.md#pages). |
| `print "Print the order":` | Its content, with a button that puts only that on paper |
| `copy "Copy the address" address` | A button that puts a text on the clipboard |
| `save "Save the orders" as "orders.csv":` with a `table` inside | A button that gives [a file for a spreadsheet](syntax.md#a-file-for-a-spreadsheet) |
| `link "Write to them" to "mailto:{client.email}"` | A link out of the app, to `https://`, `mailto:` or `tel:` |
| `title`, `heading`, `label`, `text`, `caption`, `badge`, `code` | A text expression with a semantic role |
| `rule` | Divider |
| `fact "Order" "#{order.id}"` | Two text expressions giving a name and a value |
| `metric "Count" total.count at revision(total)` | A unique metric name, integer value and optional link to a row revision |
| `metric "Refunded" orders.sum(cents) decimals 2 unit "€"` | An amount in cents, shown as € 12.50. `decimals` and `unit` are optional. |
| `bar "Request" from 8 to 45 of 3000 unit "ms"` | An interval with integer bounds and optional unit. From 0, it shows how much of how much, as in 88 / 304. |
| `button "Check" detail "Read both receipts" -> receipts()` | A visible action with typed, prebound arguments. The detail is optional. |
| `button "Delete" confirm "Delete it?" tone danger -> remove(row.id)` | It asks that question first. |
| `button "I took it" primary -> take(dose.id)` | The button that matters most. It is filled. |
| `form "Save" -> update:` with `bind id = row.id` and `field note "Note"` | A fixed argument and an editable input. The action supplies the input type. |

For a tone, append `tone good`, `tone warning`, `tone danger`, `tone muted`, `tone accent` or `tone normal`. Place a group tone before its colon. A condition can follow, as in `tone danger if late > 0`. A bar draws the part of its interval between 0 and the total, and short nonzero ones with a minimum width. Exact values appear alongside the bar. The tone of a `panel` colours its edge and its heading, and that of a `notice` all of it.

Which tab is open, what is unfolded and what somebody types in a `search` stays in their browser. It isn't a decision, so it is neither recorded nor visible to the program. Drills and agents see every tab and everything that is folded. [`frag look`](look.md) prints and draws the page as one person has it, with the tab that is open and what is filled in.

After somebody sends a form, the cursor stays in it if it is still there with something to fill in. A `details` around the form folds, and the cursor goes to its name, unless what they added stands in that `details`. Otherwise, and after a button, it goes to the first field of a form that wasn't there before. What they typed since they pressed Enter goes along, if that is the same empty field of a form for the same action. So in a quiz nobody has to wait for the next question. If they added one row and can't see what the page shows about it, a short notice names it and leads there, with up to three of its cells if it is in a table, as in “New: 31 July · Netherlands · € 12.50”. So a spark that adds something needs no message of its own. If it has one, that stands there instead, and still leads to the row. One that changes a row, moves it to another table or adds several can `say` what happened.

Use `let`, `var`, `if`, `else if`, `else` and `for … in` in pages, components and actions. Boolean expressions short circuit. `not` binds most tightly, so write `not (a == b)`. Then come `*`, `/` and `%`, addition and subtraction, ordered comparisons, equality, `and` and `or`. Parentheses make a compound condition easy to scan.

Pages and components may request table reads only. The compiler checks transitive permissions, field names, conditions, metric types, component arguments, exposed actions and bound inputs. A button or form targets an action exposed to `web`. Add `cli` and `agent` for the same interactive paths there. Waiting workflows belong to the [SQLite host](workflows.md). Two buttons can do the same, and the history has the words of the one that was pressed. Two different forms that could submit the same decision are an error, and so are a form and a button. Bind something that tells them apart. `check` can't see it if it depends on the rows or the date.

## Read a table

The [impact report](../tests/fixtures/fire-drill/impact.shr) asks how many customers saw an export failure. A row represents one account and its event count.

```text
let events = sources.sum(events)
let actual = sources.count(customer: true)
let loud = sources.sum(events, customer: true, events > 10)
for source in sources where source.customer by events desc, name:
    fact source.name "{source.events} events"
```

`sources.count()` counts all rows. Add conditions to count some of them, with commas between. `sum` takes an integer column, then conditions. Both give zero for an empty table. A loop visits the rows that were there when it began, in ascending ID order unless you say `by`. Each loop variable supports `revision` just like a row captured by `get`. See [rows](syntax.md#rows).

These expressions also work in actions and workflows. A scan depends on every row, even if a filter excludes it. A pending SQLite proposal records both the observed versions and the original table size. A newly inserted account invalidates a decision about the previous set. For a decision that only concerns one account, prefer `get(id)`.

## Share a form with an agent

The action `post(id: Int, accounts: Int, minutes: Int, message: Text)` defines the contract once. Here is the form from the impact drill.

```text
form "Post simulated update" -> post:
    bind id = incident
    field accounts "Customer accounts affected"
    field minutes "Minutes until your next update"
    field message "Message to support"
```

Each argument appears exactly once. `bind` evaluates an expression in the current screen. `field` requests an editable value. An optional `default` can be a typed expression, and one that is none leaves the field empty. The compact agent view lists editable names, labels, types and suggestions. Shrapnel checks them, merges the bound values, and runs the action’s `require` guards. Errors leave the checkpoint unchanged. The browser keeps your entries while you correct them. It also keeps what you typed in other forms when you press a button. If a form is about the row somebody has open, `bind` that row’s ID. Otherwise the text for one row is still there when they open the next. Rewind to a form to edit a prior answer on a fork.

| Shrapnel parameter | What a person gets | Agent value |
| --- | --- | --- |
| `Int` | A whole number | JSON safe integer |
| `Int` with `decimals 2` | An amount such as 12.50 or 12,50 | The cents, such as `1250` |
| `Int` with `from people show name` | A list of the rows | The ID of a row in `choices` |
| `Text` | Text that can't be blank. `lines 4` makes the box bigger. | Nonblank string |
| `Text` with `optional` | Text that can stay blank | Any string |
| `Text` with `file csv, txt` | A button to choose a file, or a place to drop it | The text of the file |
| `Bool` | Yes or No | JSON `true` or `false` |
| Declared enum | Select menu | An exact string from `options` |
| `Date` | A date | `"2026-07-31"` |
| `Time` | A time | `"14:05"` |
| `DateTime` | A date and a time | `"2026-07-31T14:05:00"` |
| `Date?`, `Int?` and so on | The same, and it can stay empty | `null` for none |

Boolean and enum menus start unanswered unless the program supplies a default. The host checks incoming values against the declared type. Keep revisions, vectors and structs in `bind`. [The syntax guide](syntax.md#fields-of-a-form) has a form that uses all of it.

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

## What a press does

Each press on a button counts, also a quick one. Two quick taps on “Order steak” order two, and four on “Next month” go four months on. That is for a button that stays the same one. The second of two quick presses does nothing if the first one took the button away and the next row came in its place. Two quick presses are one press on a form, on a button with `confirm` or `tone danger`, and on what only opens something. Write one of those two on a button that must not count twice by accident, such as one that pays or sends. Anything else they can take back with Undo.

Whoever goes on pressing where another button came gets nothing for it and hears why, and the next press counts. The same goes for any press right after something else slid under the mouse. If the page changed while they were on their way to something, or up to a quarter of a second before they set out, they came for what was there then. They get that, wherever it is now, or nothing and a word about it. From about half a second after the change they get what is there, because they can have seen it on their way.

Nobody has read that at once, so presses there do nothing for another third of a second. Whoever ticks off the top of a list one by one gets each row, as soon as it has been there that long. A place that the bar or a message came up over takes two seconds. You write nothing for this, and it doesn’t depend on how long a change takes to save. What somebody presses meanwhile waits for its turn.

A form always goes if somebody typed or picked something in it since the last time, also right after the one before. Somebody who holds a key down presses once. On a computer the cursor starts in the first field, if one form in sight begins with an empty field that has to be filled in. A `details` that begins with a form puts the cursor there when somebody opens it.

## What makes the same screen useful to an agent

For typed values an agent can process directly, declare a struct and add `evidence Account { name: source.account, failures: source.failures, customer: source.customer }` to a screen or component. The agent gets a `facts.Account` array in display order. See [the trial guide](trials.md#make-another-app-testable) for a complete example.

Every button and form creates a choice. On a page with only plain buttons, such as a game, pressing `2` presses the second button. On a page with a form, a `search`, or a button with `confirm` or `tone danger`, digits press nothing and the buttons show no number, because a digit can be meant for a field. The runtime resolves a choice immediately to its action and typed arguments. A saved history will never reinterpret the number on a different screen. A text agent receives the visible copy, timing intervals, labeled choices, outcomes, prior decisions and links to earlier checkpoints. It receives no layout instructions in `--brief` mode.

The player filters choices by channel and grants at each step. The full development CLI also has authoring tools like `state`, `call` and `tools`. Those expose lower-level workspace data and actions. Give an evaluated agent the player interface only. Treat button labels, details, bound arguments and anything you render as visible information.

## What a revision means

`let delivery = mail.get(id)` captures a snapshot. `revision(delivery)` is a `Revision` identifying the write that produced that snapshot. You can store it, compare it for equality, or link to it from a metric. The compiler rejects using a row ID as a revision or doing arithmetic on one. A revision has meaning within its own history. It is neither a timestamp nor proof of permission. To know when something happened, keep a column with `now()`.

[Checkout](../tests/fixtures/fire-drill/checkout.shr) saves the mail revision when each draft is created. An intervening send changes one of the two. The review action can check each draft separately.

```text
let current = revision(delivery) == draft.based_on
if which == Delivery.All or (which == Delivery.Unchanged and current):
    mail.update(id, sent: delivery.sent + 1)
```

`metric "Count" total.count at revision(total)` lets an author identify the relevant write. The player maps the cited revision to the checkpoint **before** that write. The starting seed has no prior action. For a count from several rows, choose a specific row to explain and describe that choice. The runtime cannot infer a root cause from a number.

## Turn a teaching example into a test

An `example` is a typed path followed by expected final metrics. Arguments can use literals, enums, structs and pure functions. The path must use visible web choices and reach a screen with no remaining decisions. Unknown labels, missing actions, unfinished paths and wrong counts fail the build. Shrapnel packages successful examples as replayable comparison runs. Changing just an example or a comment preserves the run fingerprint.

## Review the same proposal together

Use `audience agent:` and `audience web:` for role-specific parts of a page. For a part that only one person or a few should see, use [`me()`](syntax.md#who-does-it) in an `if`. Declare the action as a `draft` to require a second participant's approval. In a shared room a human can change the evidence while the draft is pending. See [the live drill](../tests/fixtures/fire-drill/live.shr) and [the review protocol](sessions.md). Run it with `./frag --app tests/fixtures/fire-drill/live.shr serve --demo`.

## What the experiment still needs

- **Several rows in one form.** A form is one decision with a fixed number of fields. Editing a list of rows at once would help responders assemble a plan from several findings.
- **Larger tables.** Scans are deliberately conservative. Pagination, joins and finer-grained dependency checks would help real inboxes.
- **Long histories.** The current player replays a small run from its seed. It limits runs to 128 decisions and 256 KiB of compact JSON. Larger apps need snapshots and versioned migrations.

The shared host uses session-wide roles. Independently managed teams would need per-room access control, retention and a migration policy.
