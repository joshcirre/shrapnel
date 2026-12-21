# Write Shrapnel. Run Frag.

Use `app Name` at the top of a `.shr` file. Declare names before using them. A colon opens an indented body. Use spaces, line up siblings and dedent to finish the block. Blank lines and `//` comments are fine. Keep braces around record fields. Calls, records and model instructions joined with `+` can span lines.

[Install Frag](alpha.md#install-frag) once. Run commands that reference `examples/` from the repository root. See [Contributing](../CONTRIBUTING.md) to test changes to the compiler.

## A page with a greeting

Save this as `postcard.shr`. Try changing the greeting, or call `Greeting("Jo")` a second time.

```shrapnel
app Postcard

component Greeting(name: Text):
    panel:
        heading "Hello, {name}."
        text "Your draft is ready."

page "Inbox":
    title "Review a draft"
    Greeting("Maya")
```

Run `frag --app postcard.shr page --out postcard.html` and open the HTML file. A `page` describes a screen, a `component` is reusable, and `{name}` inserts a value into text. Only a name or a field works between the braces. Name anything else with `let` first.

Try the [counter](../examples/frag/counter.shr) for a working button. Run `frag --app examples/frag/counter.shr pack --out counter.html` and open the file. Each click calls a `spark` that immediately updates one row. Its `pub(web)` declaration makes the button available only through the web player.

## An agent that waits for you

In [Dispatch](../examples/frag/dispatch.shr), a model suggests a teammate. A person gets the last word.

```shrapnel
app Dispatch

table tickets { id: Int, title: Text, owner: Text }
struct Pick { name: Text }

signal Model.suggest(title: Text) -> Pick
signal Review.approve(name: Text) -> Bool

wire Model.suggest = model "Pick a teammate."
wire Review.approve = approval

pub(cli) fuse assign(id: Int):
    needs tickets.write, Model.suggest, Review.approve

    let ticket = tickets.get(id)
    pick <- Model.suggest(ticket.title)
    ok <- Review.approve(pick.name)

    if ok:
        tickets.update(id, owner: pick.name)
```

Each `signal` declares a request and its reply type. `wire` selects the provider. `pub(cli)` lets the CLI start this fuse. The first lines of its body declare what it can use with `needs` and, optionally, which errors it can raise with `fails { Problem }`.

Use `let` for a local value. Use `<-` inside a fuse for a typed reply. A model, external read or human review can pause the fuse. The journal remembers the exact request and answer across process exits. Review still requires a human decision.

The [seed](../examples/frag/dispatch.seed.json) lives beside the source, with the same filename stem.

```json
{"tickets":[{"id":1,"title":"The checkout times out","owner":""}]}
```

Play the model yourself. Start with a fresh journal, answer the first request, then export the pending review.

```sh
dir=$(mktemp -d)
frag --app examples/frag/dispatch.shr --db "$dir/tickets.sqlite" call assign '{"id":1}'
frag --app "$dir/tickets.sqlite" resume 1 --step 1 '{"name":"Maya"}'
frag --app "$dir/tickets.sqlite" save-run 1 --out "$dir/inbox.shrun"
frag recover "$dir/inbox.shrun"
```

The result should show one reused reply and `Review.approve` waiting for a decision about Maya. For a repeatable test, run `frag test examples/frag`. It replays the [saved reply](../examples/frag/dispatch.test.json) and checks that the same review request appears.

## A draft you can test

A `draft` proposes a change in a shared session. In the [Outbox drill](../examples/frag/outbox.shr) the agent proposes publishing a note. The count stays at zero until a reviewer approves.

```shrapnel
app Outbox

table notes { id: Int, ready: Bool }

pub(agent) draft publish(id: Int):
    needs notes.write

    notes.update(id, ready: true)

drill "A person gets the last word":
    agent publish(1)
    expect pending
    expect "Ready" == 0
    approve
    expect "Ready" == 1

page "Outbox":
    needs notes.read
    metric "Ready" notes.count(ready: true)
    button "Publish" -> publish(1)
```

Run `frag test examples/frag/outbox.shr` to check the drill. A drill is a scripted test. Its `approve` step runs on a fresh copy of the seed.

Write `open fn` or `open drill` to let [one customer's version](customers.md) of the app replace it.

## What it doesn't have

Know these before you choose it for an app.

- **Deleting a row.** Add a column such as `archived: Bool` and leave those rows off the page.
- **A clock, dates and random numbers.** An action sees its rows and what somebody entered, which is why it always replays the same way. Enter a date as text or as a number.
- **Decimals.** Store cents as an `Int`.
- **The rest of a division.** There is no `%`. Write `a - a / b * b`.
- **Adding up part of a table.** `count` takes a filter and `sum` doesn't. Keep the total in a row and update it with each change.
- **Changing a `let` value.** It keeps its first value, so a total can't grow in a loop.
- **Working on text.** You can join and compare it. There are no functions for capitals, parts or length.

## Reading older programs

Files beginning with `workspace Name {` keep the original brace syntax. Existing code and saved runs open without conversion. The two spellings share a compiler, permission system, interpreter and executable identity. A new checkpoint containing indented source advertises `layout/v1` so readers can check compatibility.

| Indented app | Brace syntax | Meaning |
| --- | --- | --- |
| `app Inbox` | `workspace Inbox { … }` | One program |
| `signal` | `effect` | Typed request |
| `wire Review.ask = approval` | `provide { Review.ask: approval }` | Who answers |
| `pub(web, cli) spark` | `expose web, cli action` | Immediate operation |
| `pub(agent) draft` | `expose agent proposal` | Change requiring review |
| `pub(cli) fuse` | `expose cli workflow` | Operation that can pause |
| `ok <- Review.ask(name)` | `let ok = await Review.ask(name)` | Request a reply |
| `page` | `screen` | User interface |
| `drill` | `scenario` | Test with participants |

Both use `table`, `struct`, `enum`, `fn`, `if`, `else`, `for`, `component`, `example` and `expect`. Use `import helpers` for a sibling `helpers.shr` containing functions, components and types. A `shard` is a piece of a [saved run](recovery.md), so reusable UI stays a `component`.

See a [working form](../src/templates/inbox.shr), [compiler queries](inspection.md), [browser controls](browser.md) and the [reference for types, permissions and providers](workflows.md#language-reference).
