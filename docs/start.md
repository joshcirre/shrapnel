# Make an app with Shrapnel

One `.shr` file holds a whole app: its tables, the actions that change them, one page, and drills that test it. Most apps need no more than this page. `frag docs WORD` prints the rest about one thing, such as `frag docs undo`, `frag docs "group by"` or an error message in quotes.

## How to work

1. **Write the whole program at once**, as `app.shr` in a folder of its own. Commands find it there. Name any other, as in `frag check jobs.shr` and `frag --app jobs.shr desktop …`.
2. **`frag check`** names every mistake that it can find, each with its line and what to write there. Repair them all before you run it again. Then it runs the drills.
3. **`frag look`** does what a person would do on a copy, and prints the page as text. You need no browser script. What is in brackets can be pressed.
   ```sh
   frag look 'fill Name: Ana' 'press Add a client'
   frag look --after "A job gets late" 'press Paid: Hedge' 'open Paid' --picture paid.png
   ```
   `--after` begins with what a drill did. The steps are `open TAB`, `fill FIELD: VALUE`, `press BUTTON`, `find TEXT`, `undo`, `me Maya` for somebody else and `now 2026-07-04T14:05`. If a name is there more than once, the detail says which: `press Paid: Hedge`, or `fill Save: Hedge > Day: 2026-07-04` for a field of that form. Look at a picture before you say that it is done, for a phone with `--width phone`.
4. **`frag hunt`** tries thousands of presses by itself and finds what makes the app fail.
5. **Hand it over**, and say what it can't do.

| For | Do this |
| --- | --- |
| One person | `frag desktop --out Jobs.app --id com.example.jobs` makes an app that keeps its own data, for this kind of computer. Leave out `.app` on Linux. Delete the old one first. `Jobs.app/Contents/MacOS/Jobs --data try --no-window` tries it without a window. It prints an address and runs until you stop it. |
| Several people | `frag keys --out members.json Ana Ben`, and then `frag serve --members members.json --lan`. It prints the command that makes a link for each of them. `frag serve --demo` tries it as others. You write no users and no passwords. See `frag docs share`. |
| A terminal | `pub(cli) spark start(what: Text, at: Time?):`, and `frag run start Hedge --at 09:00` tries it. `frag desktop --out hours` makes the command `./hours start Hedge`. |
| A device or a script | `pub(http) spark check(code: Text) -> Bool:` with a `return` answers `POST /call/check` of `frag serve`. `frag docs device` |
| Anybody with a browser, if nothing has to be kept | `frag pack --out jobs.html` makes one file. |

## A whole app

```shrapnel
app Jobs

enum Kind { Garden, Repair "Small repair" }

table clients { id: Int, name: Text }
table jobs {
    id: Int, client: Int, what: Text, kind: Kind, day: Date?
    cents: Int = 0, paid: Date?
}

fn on(day: Date?) -> Text:
    if day == none:
        return "No day yet"
    return format(day, "ddd D MMM")

// A function and a component can take a row. The type is the name of the table.
fn late(job: jobs) -> Bool:
    return job.paid == none and job.day != none and job.day < today()

pub(web) spark add_client(name: Text):
    needs clients.write
    require clients.count(name: trim(name)) == 0 else "You have that client."
    clients.insert(name: trim(name))

pub(web) spark plan(client: Int, what: Text, kind: Kind, day: Date?, cents: Int):
    needs jobs.write
    let found = clients.get(client)
    let id = jobs.insert(client: client, what: trim(what), kind: kind, day: day, cents: cents)
    say "{what} for {found.name} is job {id}."

pub(web) spark change(job: Int, what: Text, day: Date?, cents: Int):
    needs jobs.write
    jobs.update(job, what: trim(what), day: day, cents: cents)

pub(web) spark pay(job: Int, on: Date?):
    needs jobs.write
    jobs.update(job, paid: on)

pub(web) spark remove(job: Int):
    needs jobs.write
    jobs.delete(job)

component Job(job: jobs):
    let client = clients.get(job.client)
    panel:
        heading "{job.what} for {client.name}"
        text "{job.kind}, {on(job.day)}" tone danger if late(job)
        button "Paid" detail job.what -> pay(job.id, today())
        details "Change {job.what}":
            form "Save" detail job.what -> change:
                bind job = job.id
                field what "What" default job.what
                field day "Day" default job.day
                field cents "Price" decimals 2 default job.cents
            button "Delete" detail job.what confirm "Delete {job.what}?" tone danger -> remove(job.id)

page "Jobs":
    title "Jobs"
    let late = jobs.count(paid: none, day < today())
    grid:
        metric "To be paid" jobs.sum(cents, paid: none) decimals 2 unit "€"
        metric "Late" late tone danger if late > 0
    tabs:
        tab "To do":
            if jobs.count(paid: none) == 0:
                text "Nothing to do. Add a job."
            search "Find a job":
                for job in jobs where job.paid == none by day, what:
                    Job(job)
        tab "Add":
            if clients.count() > 0:
                form "Add a job" -> plan:
                    field client "For" from clients show name
                    field what "What" suggest jobs.what
                    field kind "Kind" default Kind.Garden
                    field day "Day" default today()
                    field cents "Price" decimals 2
            form "Add a client" -> add_client:
                field name "Name"
        tab "Paid":
            let this = year(today())
            save "For your accountant" as "jobs-{this}.csv":
                table "Day", "What", "Kind", "Price":
                    var total = 0
                    for job in jobs where job.paid != none and year(job.paid) == this by paid:
                        row job.paid, job.what, job.kind, decimal(job.cents, 2)
                        total += job.cents
                    row "", "Together", "", decimal(total, 2)
            table "Day", "What", "Price":
                for job in jobs where job.paid != none by paid desc, what limit 50:
                    row on(job.paid), job.what, decimal(job.cents, 2):
                        button "Not paid" detail job.what -> pay(job.id, none)

drill "A job gets late, and is paid":
    today 2026-07-01
    human add_client("Ana")
    human add_client("Ana") expect blocked "You have that client."
    human plan(1, "Hedge", Kind.Repair, 2026-07-03, 8050)
    expect says "Hedge for Ana"
    expect "Late" == 0
    today 2026-07-04
    expect "Late" == 1
    expect "To be paid" == 8050
    human pay(1, 2026-07-04)
    expect not "Hedge for Ana"
    expect saves "jobs-2026.csv" with "2026-07-04,Hedge,Small repair,80.50"
    human undo
    expect pay(1, 2026-07-04)
```

## The rest in short

**Types.** `Int`, `Text`, `Bool`, `Date` (`2026-07-31`), `Time` (`09:05`), `DateTime` (`2026-07-31T14:05`), your `enum`, your `struct Size { wide: Int }`, and `Vec<Text>`. With a `?` it can be none. Money is cents in an `Int`.

**None.** Check it with `if due != none:` before you show it or calculate with it. A `where due != none` counts too, but a check inside of a function doesn't. `due ?? today()` says what to use instead.

**Values.** `let` stays the same, and `var total = 0` changes with `total += 1`. `var names: Vec<Text> = []` needs its type. `"{job.what} on {day}"` puts values in a text. `for day in 1 to 7:` has both ends. `break` and `continue` work.

**Dates.** `due + 7` is a week later, `today() - due` is days, `now() - started` is minutes, and `seconds(started, now())` seconds. `add_months(due, 1)`, `date(year(today()), month(today()), 1)`, `weekday(due)` (1 is Monday), `format(due, "dddd, D MMMM YYYY")`, `format(now(), "HH:mm")`.

**Rows.** `let job = jobs.get(id)`, `clients.get(job.client).name` for one column, `let id = jobs.insert(…)` with every column that has no default and no `?`, `update(id, …)`, `delete(id)`. `jobs.find(client: id)` is the ID of the first that fits, or none. `count(paid: none, day < today())`, `sum(cents, client: id)`, and `max(day)` and `min(day)`, which can be none. `for job in jobs where job.client == id by day desc, what limit 5:`. `by late(job) desc` works too. The first rows of a new app go in `app.seed.json`, as in `{"clients":[{"id":1,"name":"Ana"}]}`, each with its `id`.

**Actions.** `needs` names the tables that an action changes, or that a function changes for it. Reading needs no such line. A `require` that fails undoes all of the action. `say` tells the person what came of it. One action can't call another. What two share goes in an `fn`. `random(1, 6)` is for an action. `pub(web) final spark` can't be undone, and neither can what came before.

**Who it is.** `me()` is the name of whoever acts or looks, from the key they signed in with. Don't ask for it in a field. Write `jobs.insert(who: me(), …)`, and `if people.count(name: me(), boss: true) > 0:` around what is only for a boss. Everybody has a page of their own then, and sees of others' steps only that something happened.

**Without a button.** What has `pub(cli)` or `pub(http)` needs no page. `-> Int` and a `return` give something back, also from a `pub(cli, http) fn`, which only asks. Whoever calls can name a row that is gone, so begin with `require jobs.count(id: id) > 0 else "There is no job {id}."`.

**Text.** `lower upper trim len contains starts_with ends_with replace repeat split join slice`, `number(text)`, `read_decimal(text, 2)` and `read_date(text)` are none if it isn't one, `read_csv(text)` gives lines of cells, `decimal(cents, 2)`, `pad(7, 3)`. Also `min max abs`.

**Lists.** `list += [item]`, `first(list)`, `last(list)`, `sorted(list)`, `sorted(list, desc)`, and `for one in tally(list):` for each different item, most first, with `one.item` and `one.count`.

**The page.** `title heading text label caption badge` with a text, `fact "Name" text`, `metric "Name" number`, `bar "Used" from 0 to used of limit`. Groups are `header panel notice stack row grid`. `details "More":` is folded, and `search`, `tabs` and `print "Print it":` hold other parts. A `row` in a `table` can end in `:` with buttons, or with `details` for a form. `copy "Copy it" text`, `link "Mail" to "mailto:{email}"`. Undo, Redo and History are always there. Colours are `tone good`, `warning`, `danger`, `accent` and `muted`, and there is no other styling. `notify "{job.what} is due."` in an `if` or a `for` tells whoever the page is for, once.

**Files.** What is in a `save` is only in the file. `as "order.csv" with ";":` is for a spreadsheet in Dutch, German or French, and writes 12,50.

**Forms.** Each parameter of the action has a `field`, or a `bind` that nobody sees. A field is a box, a date, yes or no, a list of an enum, or `from clients show name`. After the label go `default`, `optional` for a Text that may stay empty, `suggest jobs.what` for the texts of a column to pick from, `lines 4`, `decimals 2`, or `file csv, txt` for the text of a file. `detail` says which row a button or form is about, on the page and in the history. `primary` is for the button that matters most. Two forms for one action, or a form and a button, need a `bind` with another value in each.

**Drills.** A drill begins on 1 January 2026 with the seed. `given jobs(what: "Hedge", …)` on top replaces its rows of that table. `human` presses what is on the page then, with each field. `expect blocked` has the whole sentence of a `require`. A metric is a number, `8050` for 80.50, and a fact or a table row a text, `"80.50"`. `expect "Hedge"` looks for words anywhere, or `expect not`. `now 2026-07-04T14:05` sets the time, and `me "Maya"` says who does and sees what follows. `for day in 0 to 6:` repeats the steps below it. `call check("4711") expect gives true` is for what has no button. `expect on(none) == "No day yet"` asks a function, and `expect not undo` is for a `final`.

**Rules.** `always "Every job has a client":` with `jobs.count(client: 0) == 0` below it is tried after every step of a drill, and `frag hunt app.shr` looks for a way to break it. It stops nobody.

**A model, or a person who agrees first.** A button starts a `fuse`, which waits days for an answer. See `frag docs fuse`.

**Much work.** An action or page stops after 1,000,000 steps. A file of 10,000 lines fits if each asks for equal values, as in `jobs.find(what: what)`, and about 500 with a loop over all rows for each.

## What it can't do

Say so before you begin. `frag docs reminders` and the like say what to do instead.

- **Actions that start by themselves.** A page can `notify`.
- **A page that remembers.** It can't see which tab is open. There is one page, with `tabs`.
- **Charts, calendars, pictures, sounds and attached files.** There are tables, metrics and bars.
- **The network.** No requests and no e-mail that sends itself. A `link` opens the person's own mail.
- **Fields that depend on each other in one form.** Write a form for each case.

## Wrong guesses

| Instead of | Write |
| --- | --- |
| `a ? b : c`, `x = if …` | An `if` with a `var`, or a function |
| `null`, `&&`, `\|\|`, `!paid`, `elif` | `none`, `and`, `or`, `not paid`, `else if` |
| `12.50`, `9:30`, `"2026-07-31"` | `1250`, `09:30`, `2026-07-31` |
| `jobs.filter(…)`, `.map(…)`, `.sort(…)` | `for job in jobs where … by …:` |
| `while`, `0..7` | `for i in 0 to 6:` |
| `if add(x) > 0:`, `ids += [jobs.insert(…)]` | `let id = add(x)` first. What changes rows stands alone. |
| An `if` around a `field` | The `if` around the whole form, and a form for each side |
| A form at the end of a `row` | `details "Change":` with the form in it |
| A function below where it is used, or one that calls itself | Above it, and a `for` |

## More

`frag docs WORD` knows the words of this page, the commands, and what other languages call it. This page leaves out most of `share`, `agents`, `terminal`, `device`, `update` (a new version for the rows that people have) and `report` (errors from other computers).
