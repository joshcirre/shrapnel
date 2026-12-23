# Working on this Shrapnel project

Read `README.md` for this example. The expected CLI version is in `.shrapnel-version`.

- Run `frag doctor --json` to check the install. Run `frag check --json` for the program's types, providers and grants. Run `frag test --json` after each edit (or `frag test --affected --explain` across multiple workspaces).
- Run `frag guide [syntax|fuses|drills|hunt|upgrades]` for offline reference matching the installed `frag` binary.
- Use `frag query --json` to inspect declared permissions and actual calls. Add `--effect NAME` or `--writes TABLE` to narrow the results.
- Edit `app.shr` and the public seed in `app.seed.json`. A neighboring `app.test.json` is a recorded test. It compares each request and the final review. Explain a changed review before updating the fixture.
- Use the indented `app` syntax. A `spark` runs immediately, a `draft` needs shared review and a `fuse` can pause at `<-`. Declare outside work with `signal` and choose a provider with `wire`. Return typed data from a named read. Keep model choices explicit. Use preview providers for draft writes. A provider binding is a name the host must authorize.
- `frag tools` lists operations exposed to agents. A fuse exposed only to the CLI can still run through its host.
- Use fresh paths for exported copies. Keep secrets, real customer data, SQLite history and private recordings out of commits. Never infer approval from a replay.

## The language on one page

This is a whole app. It runs as it is. `frag --app plants.shr test` runs its drill, and `frag --app plants.shr serve --demo` opens it.

```shrapnel
app Plants

enum Place { Inside, Garden "In the garden" }

table rooms { id: Int, name: Text }
table plants { id: Int, name: Text, place: Place, room: Int, cents: Int, every: Int, watered: Date?, note: Text }

// A `?` means it can be none. Check that before you use it.
fn next(watered: Date?, every: Int) -> Date:
    if watered == none:
        return today()
    return watered + every

fn thirsty() -> Int:
    needs plants.read
    var count = 0
    for plant in plants where plant.place == Place.Inside:
        if next(plant.watered, plant.every) <= today():
            count += 1
    return count

pub(web, agent) spark add(name: Text, place: Place, room: Int, cents: Int, every: Int, watered: Date?, note: Text):
    needs plants.write, rooms.read
    let home = rooms.get(room)
    require every > 0 else "Say how many days go by between."
    plants.insert(name: trim(name), place: place, room: home.id, cents: cents, every: every, watered: watered, note: note)

pub(web, agent) spark water(plant: Int):
    needs plants.write
    plants.update(plant, watered: today())

pub(web) spark remove(plant: Int):
    needs plants.write
    plants.delete(plant)

pub(web) spark add_room(name: Text):
    needs rooms.write
    require rooms.count(name: trim(name)) == 0 else "You have that room."
    let id = rooms.insert(name: trim(name))

component Plant(plant: plants):
    needs rooms.read
    let room = rooms.get(plant.room)
    let due = next(plant.watered, plant.every)
    panel:
        heading "{plant.name} in {room.name}"
        if due < today():
            text "{today() - due} days late" tone danger
        fact "Next" format(due, "dddd, D MMMM")
        button "Water" detail plant.name -> water(plant.id)
        details "More":
            fact "Place" "{plant.place}"
            fact "Paid" decimal(plant.cents, 2)
            button "Delete" detail plant.name confirm "Delete {plant.name}?" tone danger -> remove(plant.id)

page "Plants":
    needs plants.read, rooms.read

    title "Plants"
    metric "Thirsty" thirsty() tone warning if thirsty() > 0
    metric "Spent on the garden" plants.sum(cents, place: Place.Garden) decimals 2
    tabs:
        tab "Plants":
            if plants.count() == 0:
                text "Nothing grows here yet."
            search "Find a plant":
                for plant in plants by watered desc, name:
                    Plant(plant)
        tab "Add":
            form "Add" -> add:
                field name "Name"
                field place "Where" default Place.Inside
                field room "Room" from rooms show name
                field cents "Price" decimals 2 default 0
                field every "Days between" default 7
                field watered "Last watered" default today()
                field note "Note" optional lines 3
            form "Add a room" -> add_room:
                field name "Name"

drill "A plant gets thirsty":
    today 2026-07-01
    human add_room("Kitchen")
    human add("Fern", Place.Inside, 1, 1250, 3, 2026-07-01, "")
    expect "Thirsty" == 0
    today 2026-07-04
    expect "Thirsty" == 1
    human water(1)
    expect "Next" == "Tuesday, 7 July"
    human add_room("Kitchen") expect blocked "You have that room."
```

## A resumable fuse on one page

A `fuse` pauses at `<-` for a host-authorized provider and resumes from its journal. Test it offline with fuse drills and `always` invariants:

```shrapnel
app Triage

table assignments { id: Int, title: Text, owner: Text }
struct Pick { name: Text }
enum Problem { EmptyTitle }

signal Model.suggest(title: Text) -> Pick
signal Review.approve(name: Text) -> Bool
signal Notify.sent(owner: Text)

wire Model.suggest = model "Pick a teammate."
wire Review.approve = approval
wire Notify.sent = preview

pub(cli) fuse assign(title: Text):
    needs assignments.write, Model.suggest, Review.approve, Notify.sent
    fails { Problem }
    if trim(title) == "":
        fail Problem.EmptyTitle
    pick <- Model.suggest(title)
    ok <- Review.approve(pick.name)
    if ok:
        assignments.insert(title: title, owner: pick.name)
        emit Notify.sent(owner: pick.name)

always "Every assignment has an owner":
    assignments.count(owner: "") == 0

drill "Assigning a task survives a crash":
    start assign("Fix login")
    expect waiting Model.suggest(title: "Fix login")
    crash
    reply Model.suggest Pick { name: "Maya" }
    expect waiting Review.approve(name: "Maya")
    approve
    expect emits Notify.sent(owner: "Maya")
    expect done

drill "An empty title fails cleanly":
    start assign("  ")
    expect failed Problem.EmptyTitle
```

- **Types:** `Int`, `Text`, `Bool`, `Date` (`2026-07-31`), `Time` (`09:05`), `DateTime` (`2026-07-31T14:05`), your `enum` (with the words that people read, as in `Garden "In the garden"`) and `struct`, `Vec<Text>`, and `Date?` for one that can be none. Check it with `if due != none:`, or write `due ?? today()`. Money is cents in an `Int`.
- **Dates:** `due + 7` is days, `today() - due` gives days, `now() - started` gives minutes. Months go with `add_months(due, 1)`.
- **Columns:** `done: Bool = false` in a table gives a column a fixed default, which an `insert` and the seed can leave out. Existing rows get it in an update.
- **Rows:** `insert` (without an ID, gives the new one), `update(id, …)`, `delete(id)`, `get(id)`, `count(paid: false, due < today())`, `sum(cents, paid: true)`, `max(due, paid: false)` and `min(…)` (none when no row fits), and `for row in rows where … by due desc, name limit 5:`. A row that isn't there stops the action and undoes it. A function and a component can take a row, as in `fn late(plant: plants) -> Bool:` and `late(plant)`. Everything else takes its ID.
- **Words back:** `say "Saved {name}."` in an action shows the person a short notice, once. History keeps its first 60 letters.
- **Text functions:** `lower upper trim len`, `contains starts_with ends_with`, `split(text, ", ")`, `join(list, ", ")`, `slice(text or list, 0, 3)` (the end is left out, below zero counts from the end), `first(list) ?? ""`, `last(list)`, `replace(text, old, new)`, `number(text)` and `read_date(text)` (none if it isn't one; a date is `2026-07-31`), `read_date(text, "D-M-YYYY")`, `read_decimal(text, 2)` (cents from `12,50` or `12.50`, none if unclear), `read_csv(text)` (a list of lines, each a list of cells; check `len(cells) > 3` before `cells[3]`, because one that isn't there stops the action), `decimal(cents, 2)`, `grouped(n)`, `pad(n, 3)`.
- **Other functions:** `min max abs today now year month day weekday hour minute`, `date(y, m, d)`, `time(h, m)`, `datetime(date, time)`, `format(due, "D MMM YYYY")`, `format(now(), "HH:mm")`, `random(1, 6)` (in an action only).
- **Parts of a page:** `title heading text label caption badge code rule`, `fact "Name" text`, `metric "Name" number`, `bar "Used" from 0 to used of limit`, `header panel notice stack row grid split` with a colon, `table "What", "Price":` with `row item.name, decimal(item.cents, 2)` in it for named columns, `tabs`/`tab`, `details`, `search`, `print "Print it":` for paper or a PDF, `copy "Copy it" text` for the clipboard, `save "Save it" as "list.csv":` with a `table` in it for a spreadsheet (`as "list.csv" with ";":` for a Dutch, German or French one), `link "Mail" to "mailto:{email}"` (or `https://`, `tel:`), `button`, `form`. Place `detail`, `confirm` and `tone` before the `->`. A tone can have a condition, as in `tone danger if late > 0`.
- **A file:** `field content "The file from your bank" file csv, txt` for a `Text` lets somebody choose one, and the action gets what is in it.
- **Who can use an action:** `pub(web)` a person, `pub(agent)` an agent, `pub(cli)` a terminal. An agent sees only the buttons for agents.
- **Steps in a drill:** `human water(1)`, with `expect blocked "Why."` after it if a rule stops it, `human undo`, `human redo`, `today 2026-07-04` and `now 2026-07-04T14:05`. What to check: `expect "Thirsty" == 1`, `expect "Fern"` for words anywhere on the page, `expect water(1)` for a button that is there, `expect says "Saved"` for a `say` and `expect saves "list.csv" with "Fern,12.50"` for a whole line in a file, or without the `with` for the file alone. With `expect not`, the last four are the opposite.
- **Steps in a fuse drill:** `start assign("Fix login")` (or `cli assign(...)`), `expect waiting Model.suggest(title: "Fix login")` (or `expect asks ...`), `reply Model.suggest Pick { name: "Maya" }`, `approve` or `reject`, `crash` (replays from seed + answers and checks the wait), `expect emits Notify.sent(owner: "Maya")`, `expect failed Problem.EmptyTitle`, and `expect done`.
- **Invariants:** `always "Never empty": assignments.count(owner: "") == 0` (or a read-only block with `for` and `expect`) runs after every committed drill step, every `hunt` state, and upgrade rehearsal.

Guesses that don't work, and what to write:

| Instead of | Write |
| --- | --- |
| `a ? b : c` | `if`, with a `var` or a function |
| `null`, `&&`, `!done` | `none`, `and`, `not done` |
| `plants.filter(…)`, `.sort(…)` | `for plant in plants where … by …:` |
| `plants.get(id).name` | `let plant = plants.get(id)`, then `plant.name` |
| `late(plants.get(id))` | `let plant = plants.get(id)`, then `late(plant)` |
| `12.50`, `9:30`, `"2026-07-31"` | `1250`, `09:30`, `2026-07-31` |
| `if late: water(1)` on one line | A new line after the colon |
| An `if` in a `form` | The `if` around the whole form, and a form for each side |
| `while`, `0..7` | `for day in 0 to 6:`, with both ends, and `break` to end it early |
| `text plants.count()` | `text "{plants.count()}"` |
| `id: plants.count() + 1` | Leave the ID out |

It has no reminders while the app is closed, no chosen filter or page that the program can see, no charts, calendars, pictures or network on a page, no `while` and no decimals. Declare a function above the first place that uses it. One that needs `plants.write` can change rows, and only an action or another such function can call it. Leave out the `->` if it gives nothing back. The compiler's message usually says what to write, so run `frag check` early. At the end, `frag hunt` looks for a way to break the app.
