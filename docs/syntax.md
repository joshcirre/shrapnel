# Write Shrapnel. Run Frag.

This is the whole reference, 75 KB of it. To make an app, run `frag docs` instead. It prints [one page](start.md), and most apps need no other. For one thing more, `frag docs WORD` prints only the part about it, as in `frag docs search`, `frag docs filter` or an error message between quotes.

Use `app Name` at the top of a `.shr` file. Declare names before using them. A colon opens an indented body. Use spaces, line up siblings and dedent to finish the block. Blank lines and `//` comments are fine. Keep braces around record fields. Calls, records and model instructions joined with `+` can span lines.

This page has two parts. First four small programs that run as they are. Then a reference: [types](#types), [values](#values-that-change), [loops](#loops), [actions](#actions), [operators](#operators), [rows](#rows), [functions](#functions), [text](#text), [pages](#pages), [drills](#drills), [common mistakes](#common-mistakes) and [what it doesn't have](#what-it-doesnt-have).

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

Run `frag --app postcard.shr page --out postcard.html` and open the HTML file. A `page` describes a screen, a `component` is reusable, and `{name}` inserts a value into text. [Any value fits](#text) between the braces.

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

### A fuse on a page

A button or a form can start a fuse, and people can answer it there. Everything that it waits for is a row of a table with the name of the fuse and the last word of the signal, such as `assign.suggest`.

```shrapnel
app Desk

table tickets { id: Int, title: Text, owner: Text = "" }
struct Pick { name: Text }

signal Ask.suggest(title: Text) -> Pick
signal Ask.approve(title: Text, name: Text) -> Bool

wire Ask.suggest = model "Pick a teammate for this ticket."
wire Ask.approve = approval

pub(web) spark add(title: Text) needs tickets.write:
    tickets.insert(title: title)

pub(web) fuse assign(ticket: Int) needs tickets.write, Ask.suggest, Ask.approve:
    let title = tickets.get(ticket).title
    pick <- Ask.suggest(title)
    require pick.name != "" else "Name somebody."
    ok <- Ask.approve(title, pick.name)
    tickets.update(ticket, owner: pick.name)
    say "{pick.name} has it."

fn owner(id: Int) -> Text:
    return tickets.get(id).owner

page "Desk":
    for one in assign.approve:
        panel tone warning:
            text "Give {one.title} to {one.name}?"
            button "Yes" primary -> assign.approve(one.id, true)
            button "No" -> assign.approve(one.id, false)
    for one in assign.suggest:
        text "Looking for somebody for {one.title}…" tone muted
    for ticket in tickets where ticket.owner == "":
        if assign.suggest.count(ticket: ticket.id) + assign.approve.count(ticket: ticket.id) == 0:
            button "Find somebody" detail ticket.title -> assign(ticket.id)
    form "Add" -> add:
        field title "What is wrong?"

drill "Maya gets it once somebody agrees":
    human add("Fix login")
    human assign(1)
    call assign.suggest(1, "Maya")
    expect "Give Fix login to Maya?"
    human assign.approve(1, true)
    expect owner(1) == "Maya"

drill "Nothing happens after a no":
    human add("Fix login")
    human assign(1)
    call assign.suggest(1, "Maya")
    human assign.approve(1, false)
    expect owner(1) == ""
```

- **A row has** an `id`, what the signal was asked with, and what the fuse was started with. A page can list, count and sort these rows like any other. Only the fuse fills them. `assign.approve.delete(one.id)` in a spark takes a question back.
- **An answer is an action** of the same name. It takes the `id` of the question and then the reply: `true` or `false`, or each field of a struct, so a form can have a `field` for each.
- **Nothing counts until the fuse is done.** What it changes or sends before a `<-` waits as well. A no to a signal with `= approval` ends it there. To do something after a no, write `= manual`, and look at the answer with an `if`.
- **A yes is only for what was asked.** After each answer the fuse begins again at its first line, with the rows of now and the answers so far. If it asks for something else by then, such as another name, that is a new question. So pass on everything that somebody has to agree to, as in `Ask.approve(title, cents)`. A question to a model that changed is asked again too, so give it no more than it needs.
- **A `require` that says no** after an answer leaves the question open for another one. A `fail` ends the fuse without a change.
- `me()` is whoever started it, also after somebody else answered. For a second person, ask with it, as in `Ask.approve(title, me())` for a signal with `by: Text`, and put the buttons in an `if one.by != me():`. `random` can't be used in it.
- After a `final fuse` whoever started it can't take that back. Without `final` they can, until somebody answers.
- With `pub(web, cli)` the terminal has the same: `frag run desk.shr assign 1`, then `frag run desk.shr assign.approve 1 --reply` for a yes. Without `--reply` it is a no.
- In a drill, `human` answers with what is on the page, and `call assign.suggest(1, "Maya")` is the model. The steps `start` and `reply` below are for a fuse that no page has.

A model answers if whoever runs the app gives it one, with [`frag serve --answer`](hosting.md#a-model-that-answers). Without that, put a form for it on the page. If an answer doesn't come or a `require` turns it away, the page says so by itself.

A long instruction can go over several lines. Begin each next line further in with `+` and the rest of the text, as in `+ "Never pick somebody who is away."`. A line that begins with another operator or `->` belongs to the one above it as well.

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
    metric "Ready" notes.count(ready: true)
    button "Publish" -> publish(1)
```

The rows it starts with are in `outbox.seed.json` beside it: `{"notes":[{"id":1,"ready":false}]}`.

Run `frag test examples/frag/outbox.shr` to check the drill. A drill is a scripted test. Its `approve` step runs on a fresh copy of the seed.

Write `open fn` or `open drill` to let [one customer's version](customers.md) of the app replace it.

## An app with a list and dates

This one lends things to friends. The fragments in the rest of this page belong to it. [Loans](../examples/loans/loans.shr) is the same idea as a finished desktop app, and [Hours](../examples/hours/hours.shr) tracks time and writes invoices.

```shrapnel
app Borrowed

enum Kind { Book, Tool }

table friends { id: Int, name: Text }
table loans {
    id: Int, item: Text, kind: Kind, friend: Int, cents: Int
    since: Date, due: Date?, returned: Date?
}

pub(web) spark lend(item: Text, kind: Kind, friend: Int, cents: Int, due: Date?):
    needs loans.write

    let person = friends.get(friend)
    require due == none or due >= today() else "That day has passed."
    loans.insert(item: trim(item), kind: kind, friend: person.id, cents: cents, since: today(), due: due)

pub(web) spark give_back(loan: Int):
    needs loans.write
    loans.update(loan, returned: today())

pub(web) spark remove(loan: Int):
    needs loans.write
    loans.delete(loan)

drill "A loan gets late":
    today 2026-03-01
    human lend("Dune", Kind.Book, 1, 1250, 2026-03-15)
    expect "Late" == 0
    today 2026-03-16
    expect "Late" == 1
    human give_back(1)
    expect "Late" == 0

page "Borrowed":
    title "Borrowed"
    let late = loans.count(returned: none, due < today())
    metric "Late" late tone danger if late > 0
    for loan in loans where loan.returned == none by due, item:
        let friend = friends.get(loan.friend)
        panel:
            heading "{loan.item} with {friend.name}"
            if loan.due != none:
                text "Back on {format(loan.due, "D MMMM")}"
            button "It's back" detail loan.item -> give_back(loan.id)
            button "Delete" detail loan.item confirm "Delete {loan.item}?" tone danger -> remove(loan.id)
    form "Lend something" -> lend:
        field item "What"
        field kind "Kind" default Kind.Book
        field friend "Who" from friends show name
        field cents "Worth" decimals 2 default 0
        field due "Due back" default today() + 14
```

Save it as `borrowed.shr`, with this as `borrowed.seed.json`.

```json
{"friends":[{"id":1,"name":"Maya"},{"id":2,"name":"Jo"}]}
```

```sh
frag --app borrowed.shr test
frag --app borrowed.shr serve --demo
```

The seed is what a new person starts with, so leave it out if they should start with nothing. A row in it can leave out a column that can be none, and one with a [default](#a-default-for-a-column). It needs its `id` and all the others.

### The first rows

A seed file stands next to the program and has its name: `borrowed.shr` takes `borrowed.seed.json`. Nothing in the program mentions it. Drills and `frag check` start with these rows, and so does everybody who opens the app for the first time. After that their rows are their own. A change in the file only reaches new people.

**Example rows** go in another file, `borrowed.demo.json`. Only `serve --demo` and `frag look` open the page with those. So you can look at a full page, and real people never find invented ones in their app.

If the page fails with these rows, `frag check` says at which line. It also deletes whatever the page lets somebody delete, and warns if the page fails after that. `frag desktop` refuses such an app, because whoever presses the last of those buttons only gets an error. Keep one row with a `require`, or show something else when there are none. An app that starts empty only gets its empty page tried, so write a [drill](#drills) that adds rows. Its steps fail if the page does.

| To | Do this |
| --- | --- |
| Look at your page with many rows | `frag --app borrowed.shr serve --demo --seed many.json --db many.sqlite` |
| Make such a file from rows that you typed | `frag state --json SESSION.sqlite`, and keep what is under `tables` |
| Give somebody an app that is full already | [Package a session](desktop.md#package-it-with-its-data) with `--with-data` |

## Types

| Type | What it holds | Write it as | In JSON |
| --- | --- | --- | --- |
| `Int` | A whole number. Amounts of money are cents. | `1250`, `-3` | `1250` |
| `Text` | Text | `"Maya"` | `"Maya"` |
| `Bool` | Yes or no | `true`, `false` | `true` |
| `Date` | A day | `2026-07-31` | `"2026-07-31"` |
| `Time` | Hours and minutes | `09:05` | `"09:05"` |
| `DateTime` | A day and a time, to the second | `2026-07-31T14:05`, `2026-07-31T14:05:30` | `"2026-07-31T14:05:00"` |
| `Kind` | One value of your own `enum` | `Kind.Book` | `"Book"` |
| `Pick` | Your own `struct` | `Pick { name: "Maya" }` | `{"name":"Maya"}` |
| `Vec<Text>` | A list of one type | `["a", "b"]` | `["a","b"]` |
| `Date?` | Any of these except a list, or nothing | `none` | `null` |
| `Revision` | [Which write](screens.md#what-a-revision-means) a row comes from | `revision(loan)` | a number |

In an app that has no `Date`, `today` or the like anywhere, `2026-07-31` is still a subtraction, because programs from before there were dates have to keep their meaning. Write `date(2026, 7, 31)` there.

Every table needs `id: Int`. Keep the ID of a row, an `Int`, wherever you want to find that row again. Only a function and a component can [take the row itself](#a-row-for-a-function).

Dates and times are what the calendar and the clock on the wall say. They have no time zone.

### A value that can be none

Put a `?` after the type of a column, a parameter or a result. Such a value has to be checked before you calculate with it, compare it with `<` or show it. The compiler tells you where.

```shrapnel
fn days_late(due: Date?) -> Int:
    if due == none:
        return 0
    return max(today() - due, 0)

fn soon(due: Date?) -> Bool:
    return due != none and due <= today() + 3
```

It counts as checked after `if due != none:`, after an `if due == none:` that ends in `return`, `break` or `continue`, after `require due != none else "…"`, inside of `for loan in loans where loan.due != none:`, and on the right of `due != none and …` or `due == none or …`. A column works the same way, as in `if loan.due != none:`. A `var` can lose its value again, so put it in a `let` first and check that.

Where you only need something else to use instead, write `??`. The right side is worked out when the left side is none.

```shrapnel
fn back_on(due: Date?, since: Date) -> Date:
    return due ?? since + 14
```

A text can't show a date that may be missing. `due ?? ""` doesn't help, because both sides need the same type. A function does it for every place that shows one:

```shrapnel
fn on(day: Date?) -> Text:
    if day == none:
        return ""
    return format(day, "D MMM")
```

`??` comes after `+` and before `<`, so `due ?? since + 14 < today()` compares the day that comes out of it. Put brackets around it next to anything else, as in `total + (cents ?? 0)`.

### Words for the values of an enum

People read the values of an enum too. Where a value isn't what you want them to read, write the words after it.

```shrapnel
enum Shape { Book "A book", DvdBox "DVD box", Other }

fn kept_as(shape: Shape) -> Text:
    return "Keep it as: {shape}"
```

The page, the choices of a field and every text with `{shape}` in it say DVD box. The program still writes `Shape.DvdBox`. The rows, the recorded decisions and agents also keep `DvdBox`, so you can change the words later without changing a row. Below each other the values need no commas.

## Values that change

`let` keeps its first value. `var` can get another one with `=`, `+=` or `-=`.

```shrapnel
// The most days between two loans.
fn longest_pause() -> Int:
    var most = 0
    var last: Date? = none
    for loan in loans by since:
        let before = last
        if before != none:
            most = max(most, loan.since - before)
        last = loan.since
    return most
```

Give a type where the first value doesn't say it, as in `var last: Date? = none` or `var names: Vec<Text> = []`. The function above puts `last` in `before`, because [only a `let` can be checked](#a-value-that-can-be-none) for `none`.

A loop can add to the end of a list with `names += [name]`, and to the end of a text with `list += "{name}\n"`. Neither copies what is there, so 10,000 names take ten times the steps of 1,000. In front of the rest, as in `[name] + names`, each round copies the whole list, and for 3,000 names that is [too much](#what-it-doesnt-have). A text holds a million letters.

A value that never changes is a function at the top of the file.

```shrapnel
fn days_to_pay() -> Int:
    return 30
```

## Loops

`for` goes through a list, through [the rows of a table](#rows), or from one number or day to another with `to`. Both ends are part of it, and nothing happens when the first one is the higher.

```shrapnel
component Week(monday: Date):
    for day in monday to monday + 6:
        fact format(day, "dddd") "{loans.count(due: day)} due"
```

`break` leaves the loop, and `continue` goes on with its next round. Each belongs alone on the last line of an `if`.

```shrapnel
fn free_days(from: Date, wanted: Int) -> Vec<Date>:
    var free: Vec<Date> = []
    for day in from to from + 60:
        if len(free) == wanted:
            break
        if loans.count(due: day) > 0:
            continue
        free += [day]
    return free
```

On a page they work the same way, also from inside a panel, which then shows what it has so far. A loop reads its rows before the first round, so `break` doesn't save reading them. Use `limit` and `where` for that. A `where` is worked out for all rows then too, so it doesn't see what the loop itself adds to a list. Put that question in an `if` in the loop.

A loop goes through a list as it is. Write `for name in sorted(names):` for another order.

## Actions

The page only reads, and offers buttons and forms. A change happens in an action.

| Write | What it is |
| --- | --- |
| `pub(web) spark lend(…):` | Happens at once, all of it or nothing |
| `pub(cli) spark start(…):`, `pub(http) spark check(…) -> Bool:` | The same, [called by its name](#called-by-its-name) from a terminal, or by a device or a script |
| `pub(agent) draft publish(…):` | A proposal. Nothing changes until a person approves. |
| `pub(cli) fuse assign(…):` | [Work in steps](workflows.md) that can wait for an answer |
| `pub(web) final spark vote(…):` | At once, and [nobody can take it back](#a-decision-that-stays) |

The words after `pub` say who can do it. `web` is a person on the page, also in a desktop app. `agent` is an agent. `cli` is a terminal, and `http` a request. Name more than one as in `pub(web, agent)`. A button only shows for somebody who can use it.

Begin an action with [what it changes](#what-an-action-can-change), then with what has to be true. `require due >= today() else "That day has passed."` stops it with that sentence, and then nothing it did is kept. In an `if`, write `require false else "…"`. An action has a `return` only if it [gives something back](#called-by-its-name). In any other, what it shouldn't always do goes in an `if` with an `else`. One action can't start another. Put what they share in a [function](#functions-that-change-tables).

### Say what came of it

`say` tells the person who just did something what came of it.

```shrapnel
pub(web) spark borrow_tool(item: Text, friend: Int):
    needs loans.write
    let person = friends.get(friend)
    loans.insert(item: trim(item), kind: Kind.Tool, friend: friend, cents: 0, since: today())
    say "{person.name} has {loans.count(friend: friend, returned: none)} of your things now."
```

The page shows it as long as it takes to read, or until that person does something else. The history keeps the first 60 letters with the step, for a reviewer and whoever did it. Nothing else keeps it, so what has to last goes into a row, and what has to stay in sight, such as what they need for the next step, goes into a `notice` on the page. A draft says it when somebody approves it. A function that an action calls can say something too, but a page can't. There is room for ten sentences of up to 500 letters. The rest is left out.

### Who does it

`me()` is the name of whoever decides, and on a page the name of whoever looks. It is a `Text`. With it an app can have rows that belong to somebody, and rules for some people only. In this app, everybody sees their own days and only a boss can agree.

```shrapnel
app DaysOff

table members { id: Int, name: Text, boss: Bool = false }
table days { id: Int, who: Text, day: Date, by: Text = "" }

fn is_boss() -> Bool:
    return members.count(name: me(), boss: true) > 0

pub(web) spark ask(day: Date):
    needs days.write
    require days.find(who: me(), day: day) == none else "You asked for that day already."
    days.insert(who: me(), day: day)

pub(web) final spark agree(id: Int):
    needs days.write
    let asked = days.get(id)
    require is_boss() else "Only a boss can agree."
    require asked.who != me() else "Somebody else has to agree to your own day."
    days.update(id, by: me())

drill "A boss agrees, and only then":
    me "Jo"
    human ask(2026-08-03)
    expect not agree(1)
    me "Maya"
    expect "Jo" == "3 August"
    human agree(1)
    expect not undo
    me "Sam"
    expect not "Jo"

page "Days off":
    for asked in days where asked.who == me() or is_boss() by day:
        panel:
            fact asked.who format(asked.day, "D MMMM")
            if asked.by != "":
                text "{asked.by} agreed"
            else if is_boss() and asked.who != me():
                button "Agree" detail asked.who -> agree(asked.id)
    form "Ask for a day" -> ask:
        field day "Day"
```

Its first rows say who is a boss.

```json
{"members":[{"id":1,"name":"Maya","boss":true},{"id":2,"name":"Jo"}]}
```

- The host knows the name from [the key that signed somebody in](hosting.md). A request can't give another one. So don't ask for a name in a field, and don't make passwords or codes.
- The host takes only what that person's own page offers them. So the `if` around the button above is a rule already. The `require` still holds when you put the action somewhere else on the page.
- In a [desktop app](desktop.md), in `frag play` and in a page made with `frag page` there is one person, and `me()` is `"You"`. With `serve --demo` you can switch between `Lead`, `Maya`, `Demo-agent` and `Observer`. So give the first two a row in the seed to try a rule as two people. `frag look app.shr --me Maya` prints [her page](look.md).
- A name has 1 to 60 characters, such as `Zoë van der Berg`. Two people can't have names that only differ in capitals. `==` does compare capitals, so write a name in the rows as it is in the list of members.
- In a draft, `me()` is who wrote it, also when somebody else approves it. For an agent, it is the agent's name.
- The name is kept with each decision, so a replay gives the same rows. It is no ID of a row. `members.find(name: me())` gives that one.
- `frag check` and [`hunt`](hunt.md) also open the page as people that the code or the first rows name. So let the seed have one of each kind, such as a boss and somebody who isn't.
- A decision that breaks the page of whoever makes it is refused as a mistake in the app. So is one that breaks it for one of the first two others that the code or the rows name.

An app that begins without a list of people can add everybody the first time they do something. Write that once, and use it in each action, as in `let id = my_id()`.

```shrapnel
fn my_id() -> Int:
    needs friends.write
    let found = friends.find(name: me())
    if found != none:
        return found
    return friends.insert(name: me())
```

**What others can see.** In an app that uses `me()`, the page, its buttons and its files are made for whoever asks for them. Of a step by somebody else, the history says only that something was done, not who did it or what it was. Next to the numbers on the page, a name could already say who voted for what. Attempts that were turned away show only to whoever made them. In a session that began with a version without `me()`, this goes for the older steps too, and it stays so if a later version doesn't use it. If people should see who did what, let the actions add a row to a table for that and show it on the page.

Two things show more. A draft and its author are there for every reviewer, because they decide about it. And the file of the session, like [a recording](hosting.md#let-a-reviewer-download-a-recording) of it, holds everything that everybody did.

### A decision that stays

People can take back [their own latest decisions](sessions.md#undo-and-redo). With `final` before `spark`, as in `agree` above, nobody can take this one back, and nothing that was done before it either. The page offers no Undo then. Use it for a vote, or for a month that is closed.

A reviewer can [start a room of their own](sessions.md#agent-protocol) from any step and press the button there. Nothing changes for the others, and that person sees what the page says then. So whoever may end a vote can look at the outcome before it ends. Let a `require` say who that is.

A draft needs no `final`, because an approved one can't be taken back anyway.

### Called by its name

A terminal, a device or a script has no page to press a button on. It calls an action by its name.

```shrapnel
// Something that a friend borrowed
pub(cli, web) spark borrow(friend: Text, item: Text) -> Int:
    needs loans.write
    for known in friends where lower(known.name) == lower(friend) limit 1:
        let id = loans.insert(item: item, kind: Kind.Book, friend: known.id, cents: 0, since: today())
        say "{known.name} has {item} since today."
        return id
    require false else "You have no friend {friend}."

// What somebody still has
pub(cli, http) fn has(friend: Int) -> Vec<Text>:
    var items: Vec<Text> = []
    for loan in loans where loan.friend == friend and loan.returned == none:
        items += [loan.item]
    return items

drill "Maya borrows something":
    call borrow("maya", "Dune") expect gives 1
    expect says "Maya has Dune"
    expect has(1) == ["Dune"]
    call borrow("Jo", "Emma") expect blocked "You have no friend Jo."
```

`frag run app.shr borrow maya Dune` does it in a terminal, and `frag desktop` makes a command of the app. With `pub(http)`, `frag serve` answers `POST /call/has`. No button is needed for it, and an app that only does such things needs no page. [Call an app](calls.md) has the words to type, what is piped in, the answers and the keys for devices.

`-> Int` says what the action gives back, for whoever called it. Then every way through it has to end with a `return`, or with `require false`. A button does nothing with the value. A `pub` in front of a `fn` lets somebody ask it. A function only reads then, and nobody stores what was asked.

## Operators

| Write | For | Gives |
| --- | --- | --- |
| `a + b`, `a - b`, `a * b` | `Int` | `Int` |
| `a / b` | `Int` | Rounds toward zero. `7 / 2` is `3`. |
| `a % b` | `Int` | The rest. `7 % 2` is `1`. |
| `"a" + "b"` | `Text` | `"ab"` |
| `names + ["Jo"]` | Lists | One list |
| `due + 14`, `due - 14` | `Date` | The day 14 days later or earlier |
| `today() - due` | Two `Date` | Days, as an `Int` |
| `now() + 90` | `DateTime` or `Time` | 90 minutes later. A `Time` can't go past midnight. |
| `now() - started` | Two `DateTime` or two `Time` | Whole minutes, as an `Int`. For less there is [`seconds`](#functions). |
| `<` `<=` `>` `>=` | Two of the same `Int`, `Date`, `Time` or `DateTime` | `Bool` |
| `==` `!=` | Two of any one type | `Bool` |
| `and` `or` `not` | `Bool` | `Bool`. `not` takes only what is next to it, so write `not (a == b)`. |
| `due ?? today()` | A value that can be none, and what to use then | The first one, or the second when that is none |
| `names[0]` | A list | Its first item. One that isn't there stops the action. |
| `lines[0].cents`, `longest(lines).cents` | A struct | One field of it |

Dividing by zero stops the action. So does a number beyond 9,007,199,254,740,991.

## Rows

| Write | What it does |
| --- | --- |
| `let loan = loans.get(id)` | Reads one row. `loan` keeps what it said at that moment. |
| `loans.get(id).item` | One column of a row. Use a `let` if you need more of them. |
| `loans.insert(item: "Dune", …)` | Adds a row. Name every column, except `id`, the ones that can be none and the ones with a [default](#a-default-for-a-column). |
| `let id = loans.insert(…)` | Adds it and keeps its new ID. `last = loans.insert(…)` does that with a `var`. |
| `loans.update(id, due: none)` | Changes the columns you name. |
| `loans.delete(id)` | Deletes one row. |
| `for loan in loans:` | Every row, in the order of their IDs. |
| `for loan in loans where not loan.paid by due, item desc:` | Some rows, in another order. Both parts are optional, and `where` comes first. |
| `for loan in loans where loan.due != none by days_late(loan.due) desc, item:` | The order of something that is worked out for each row. Write the name of the row in it, as in `by loan.cents / 100`. |
| `for loan in loans by since desc limit 5:` | Only the first five of them. `limit` comes last and takes any `Int`, but not one from the row. |
| `loans.count()` | How many rows there are. |
| `loans.count(returned: none, due < today())` | How many rows fit every condition. |
| `loans.sum(cents, friend: id, since >= first)` | One `Int` column added up over the rows that fit. |
| `loans.find(item: "Dune", returned: none)` | The ID of the first row that fits every condition, or none. Check that before you `get` the row, as in `if mine != none:`. |
| `loans.min(since)`, `loans.max(cents, friend: id)` | The lowest or highest `Int`, `Date`, `Time` or `DateTime` in a column. It is none when no row fits, so write `loans.max(cents) ?? 0`. |

An ID that the table picks was never used before, also not by a row that is gone. A `get`, `update` or `delete` of a row that isn't there stops the action, and nothing it did is kept. Ask first with `loans.count(id: id) > 0` if that can happen.

A deleted row is gone from the tables and the page. [Undo](sessions.md#undo-and-redo) brings it back. The history still has it, because a replay starts from the first decision. So `delete` is no way to erase what somebody wrote from the file. To do that, they delete the file.

Inside `count`, `find`, `sum`, `min` and `max` a condition starts with a column: `column: value`, or `column` with `==`, `!=`, `<`, `<=`, `>` or `>=`. Commas mean that all of them hold. In `where` you write any condition, with the name of the row: `loan.due`.

Text is sorted without regard to capitals and accents, so Émile stands next to Emile. An enum goes in the order you declared it, and a row without a value comes last. `desc` turns one part of the order around.

Rows that are equal in everything after `by` keep the order of their IDs. If the last column has `desc`, the newest of them comes first.

```shrapnel
pub(web) spark forget(friend: Int):
    needs friends.write, loans.write

    require loans.count(friend: friend, returned: none) == 0 else "They still have something of yours."
    for loan in loans where loan.friend == friend:
        loans.delete(loan.id)
    friends.delete(friend)

pub(web) spark lend_to(name: Text, item: Text):
    needs friends.write, loans.write

    let friend = friends.insert(name: trim(name))
    loans.insert(item: item, kind: Kind.Book, friend: friend, cents: 0, since: today())
```

### What an action can change

After `needs` comes each table that an action or a function changes, with `.write`. So the first line says what it can do to somebody's rows. If a function changes a table, whoever calls it says so too. What only reads a table needs no such line, and neither do the page and a component. You can still write `needs loans.read`.

### A default for a column

```shrapnel
table wishes {
    id: Int, item: Text, kind: Kind = Kind.Book
    cents: Int = 0, found: Bool = false, by: Date?
}

pub(web) spark wish(item: Text):
    needs wishes.write
    wishes.insert(item: item)
```

An `insert` can leave out a column with a default, and so can a row in the seed. A default is one fixed value, such as `0`, `""`, `false`, `2026-01-31` or `[]`. Write `today()` and anything else that has to be worked out in the `insert`. When you add a column to an app that people already use, [their rows](upgrades.md#change-the-tables) get its default. Changing a default later changes none of the rows that are there.

## Functions

These come with the language. A function of your own with the same name is used instead, but `len` and `join` are taken. The results are for 2:05 pm on Friday 31 July 2026.

| Write | Example | Result |
| --- | --- | --- |
| `lower(text)` | `lower("Ana")` | `"ana"` |
| `upper(text)` | `upper("Ana")` | `"ANA"` |
| `trim(text)` | `trim("  Ana ")` | `"Ana"` |
| `len(text or list)` | `len("Ana")` | `3` |
| `contains(text, part)` | `contains("Banana", "nan")` | `true` |
| `contains(list, value)` | `contains([1, 2], 3)` | `false` |
| `starts_with(text, part)` | `starts_with("Ana", "a")` | `false` |
| `ends_with(text, part)` | `ends_with("Ana", "na")` | `true` |
| `split(text, separator)` | `split("red, blue", ", ")` | `["red", "blue"]` |
| `split(text, "")` | `split("Ana", "")` | `["A", "n", "a"]` |
| `join(list of Text, separator)` | `join(["red", "blue"], " and ")` | `"red and blue"` |
| `replace(text, old, new)` | `replace("a-b-c", "-", " ")` | `"a b c"` |
| `slice(text or list, start, end)` | `slice("Banana", 0, 3)` | `"Ban"` |
| `slice(text or list, start)` | `slice([1, 2, 3], -2)` | `[2, 3]` |
| `first(list)` | `first([1, 2, 3])` | `1` |
| `last(list)` | `last([1, 2, 3])` | `3` |
| `replace_once(text, old, new)` | `replace_once("a-b", "-", " ")` | `"a b"` |
| `number(text)` | `number("12")` | `12` |
| `number(text)` | `number("12.50")` | `none` |
| `read_date(text)` | `read_date("2026-07-31")` | `2026-07-31` |
| `read_date(text)` | `read_date("31/7/2026")` | `none` |
| `read_date(text, pattern)` | `read_date("31/7/2026", "D/M/YYYY")` | `2026-07-31` |
| `read_time(text)` | `read_time("09:30")` | `09:30` |
| `read_decimal(text, digits)` | `read_decimal("1.247,41", 2)` | `124741` |
| `read_decimal(text, digits)` | `read_decimal("1.234", 2)` | `none` |
| `read_csv(text)` | `read_csv("Jo;12,50")` | `[["Jo", "12,50"]]` |
| `decimal(cents, digits)` | `decimal(125000, 2)` | `"1,250.00"` |
| `grouped(number)` | `grouped(1250000)` | `"1,250,000"` |
| `pad(number, digits)` | `pad(7, 3)` | `"007"` |
| `pad_left(text or number, letters)` | `pad_left("Ana", 5)` | `"  Ana"` |
| `pad_right(text or number, letters)` | `pad_right("Ana", 5)` | `"Ana  "` |
| `repeat(text, count)` | `repeat("ab", 3)` | `"ababab"` |
| `sorted(list)` | `sorted(["b", "C", "a"])` | `["a", "b", "C"]` |
| `sorted(list, desc)` | `sorted([1, 3, 2], desc)` | `[3, 2, 1]` |
| `tally(list)` | `tally(["b", "a", "b"])[0].item` | `"b"` |
| `tally(list)` | `tally(["b", "a", "b"])[0].count` | `2` |
| `min(a, b)` | `min(3, 7)` | `3` |
| `max(a, b)` | `max(2026-08-14, today())` | `2026-08-14` |
| `abs(number)` | `abs(-3)` | `3` |
| `today()` | `today()` | `2026-07-31` |
| `now()` | `now()` | `2026-07-31T14:05` |
| `date(year, month, day)` | `date(2026, 12, 24)` | `2026-12-24` |
| `date(moment)` | `date(now())` | `2026-07-31` |
| `time(hour, minute)` | `time(9, 30)` | `09:30` |
| `time(moment)` | `time(now())` | `14:05` |
| `datetime(date, time)` | `datetime(today(), 09:30)` | `2026-07-31T09:30` |
| `year(date)` | `year(today())` | `2026` |
| `month(date)` | `month(today())` | `7` |
| `day(date)` | `day(today())` | `31` |
| `weekday(date)`, Monday is 1 | `weekday(today())` | `5` |
| `hour(time)` | `hour(now())` | `14` |
| `minute(time)` | `minute(14:05)` | `5` |
| `seconds(from, to)` | `seconds(2026-07-31T14:05:09, 2026-07-31T14:07)` | `111` |
| `add_months(date, count)` | `add_months(2026-01-31, 1)` | `2026-02-28` |
| `format(date, pattern)` | `format(today(), "dddd, D MMMM YYYY")` | `"Friday, 31 July 2026"` |
| `format(time, pattern)` | `format(14:05, "h:mm a")` | `"2:05 pm"` |
| `random(lowest, highest)` | `random(1, 6)` | a number from 1 to 6 |

- `number` gives an `Int?`. It is none for anything but a whole number, so write `number(text) ?? 0` or check it. `first` and `last` are none for an empty list.
- `read_date` and `read_time` give a `Date?` and a `Time?`. Each reads one form, the one in the table, with or without spaces around it, and is none for anything else. They never guess which number is the month, and a time with seconds is none too. For a day with a time, split the text and write `datetime(day, hour)` with the two.
- A pattern for `read_date` has `D` or `DD`, `M` or `MM`, and `YYYY` or `YY`, which is 2000 to 2099. `D` and `M` take one or two digits. Write it between quotes right there. For one of two forms, write `read_date(text, "D-M-YYYY") ?? read_date(text)`.
- `read_decimal` gives an `Int?`. It reads what people can type in a field with [`decimals`](#fields-of-a-form), and also `€ 12,50`, `12.50 EUR` and `12,50-`. It is none where that field would ask, and for an empty text.
- `read_csv` reads [a file or a pasted list](#read-a-file-or-a-pasted-list).
- `slice` counts from 0 and leaves the end out. Below zero it counts from the end, so `slice(name, 0, -1)` is all but the last letter. What isn't there is left out, and nothing stops.
- `contains`, `starts_with` and `ends_with` look at capitals. Compare without them as in `contains(lower(name), lower(part))`.
- `replace_once` stops the action unless the old text is there exactly once.
- `decimal` always shows all the digits that you ask for. Write how many as a number from 1 to 6, not as a `let`. The same goes for `read_decimal`.
- `pad_left` and `pad_right` add spaces up to that many letters, and leave a longer text as it is. That is for a file or a text to copy. A page shows many spaces as one, so use a `table` there.
- `sorted` puts a list in the order that [rows](#rows) have: texts without regard to capitals and accents, and an enum as you declared it.
- `tally` gives each different item of a list once, those that are there most often first, as in the example below. It takes one step for each item.
- `min` and `max` take two values. Use a `var` for more.
- A date pattern has `YYYY YY`, `MMMM MMM MM M`, `DD D` and `dddd ddd`. A time has `HH H`, `hh h`, `mm`, `ss`, `a` and `A`. Names of months and days are English. Write other words outside of the pattern.
- The functions for a date also take a `DateTime`, and so do the ones for a time.
- `seconds` counts from one `DateTime` to another, and is below zero if the second one is earlier. For how long something took, write `seconds(started, now())` in the action that ends it. To give somebody 30 seconds, keep when it began and write `require seconds(began, now()) < 30 else "Too late."`, because `+` goes by minutes. On a page `now()` has no seconds.
- `random` works in a spark, a draft or a fuse, and in a function that only those call. A page can't use it.

```shrapnel
table words { id: Int, word: Text, times: Int }

// The hundred words that are in a text most often.
pub(web) spark count_words(content: Text):
    needs words.write
    for one in slice(tally(split(lower(content), " ")), 0, 100):
        words.insert(word: one.item, times: one.count)
```
`today()` and `now()` are the moment on [the person's computer](desktop.md#dates-and-the-clock). If several people [share the app](hosting.md#whose-clock), it is the same for all of them, and that of the computer that runs it. On a page, `now()` goes by the minute. That moment is stored with each decision, so a replay sees the same one. A fuse keeps the moment when it started, also when the answer comes a week later.

Declare a function above the first place that uses it. It can't call itself.

```shrapnel
// A whole percentage, to the nearest one.
fn percent(part: Int, all: Int) -> Int:
    if all == 0:
        return 0
    return (part * 100 + all / 2) / all

fn this_month() -> Int:
    let first = date(year(today()), month(today()), 1)
    return loans.count(since >= first, since < add_months(first, 1))
```

### A row for a function

A function and a component can take a row. Write the name of the table as the type, and give it the name of a row, from a `for` or a `let`, or a row right from its table, as in `late(loans.get(id))`.

```shrapnel
fn late(loan: loans) -> Bool:
    return loan.returned == none and loan.due != none and loan.due < today()

component Loan(loan: loans, friend: friends):
    text "{loan.item} with {friend.name}" tone danger if late(loan)

component LateLoans():
    for loan in loans where late(loan) by due:
        let friend = friends.get(loan.friend)
        Loan(loan, friend)
```

It is the row as it was when somebody read it, also after an `update`. A row can't go anywhere else: not into a list, a column, a result or an action, which all take its ID.

### Functions that change tables

A function can insert, update and delete rows of the tables that it names with `.write`. Leave out the `->` if it gives nothing back.

```shrapnel
fn must_be_out(loan: Int):
    let found = loans.get(loan)
    require found.returned == none else "{found.item} is back already."

fn lend_again(loan: Int, friend: Int) -> Int:
    needs loans.write
    must_be_out(loan)
    let old = loans.get(loan)
    loans.update(loan, returned: today())
    return loans.insert(item: old.item, kind: old.kind, friend: friend, cents: old.cents, since: today())

pub(web) spark pass_on(loan: Int, friend: Int, due: Date?):
    needs loans.write
    let person = friends.get(friend)
    let new = lend_again(loan, person.id)
    loans.update(new, due: due)
```

Only an action can call it, or another function that changes tables. The same goes for a function that says something. A page can't, and neither can a `where`. Give its result a name with `let`, put it in a `var`, or call it on a line of its own. It can't be a part of something longer, so write `let new = lend_again(…)` before `if new > 3:`. When something stops it, nothing is kept of the whole action. `return` without a value leaves a function that gives nothing back.

## Text

Any value fits between braces, with quotes of its own: `"{friend.name} has {loans.count(friend: friend.id)} since {format(loan.since, "D MMMM")}"`. A date shows as `2026-07-31`, and a `DateTime` as `2026-07-31 14:05`. Show a list with `join`.

A `$` before a brace is only a dollar sign, so `"${decimal(1250, 2)}"` shows `$12.50`. To show a brace itself, write `raw "{like this}"`. In a normal text, `\n` starts a new line and `\"` is a quote. A page shows new lines, also the ones that people typed in a field with `lines`.

### Read a file or a pasted list

`read_csv` gives the lines of a text, and each is a list of its cells. It reads what banks and spreadsheets write, and what somebody copies out of a spreadsheet. To let people choose a file, write [`field content "The file from your bank" file csv, txt`](#the-text-of-a-file) in the form.

```shrapnel
table payments { id: Int, day: Date, name: Text, cents: Int }

pub(web) spark add_payments(content: Text):
    needs payments.write
    let before = payments.max(id) ?? 0
    var added = 0
    for cells in read_csv(content):
        if cells[0] == "Date":
            continue
        require len(cells) == 3 else "“{join(cells, ", ")}” isn't a day, a name and an amount, so nothing was added."
        let day = read_date(cells[0], "D-M-YYYY")
        require day != none else "“{cells[0]}” is no day, so nothing was added."
        let cents = read_decimal(cells[2], 2)
        require cents != none else "“{cells[2]}” is no amount, so nothing was added."
        if payments.count(id <= before, day: day, name: cells[1], cents: cents) == 0:
            payments.insert(day: day, name: cells[1], cents: cents)
            added += 1
    say "{added} added."
```

- **Between two cells** stands a tab, else a `;`, else a comma. The first line that has one of them decides for the whole text.
- **Quotes** around a cell go, and what is in them stays together, also a `;` or a new line. A quote that doesn't close at the end of a cell is a letter like any other.
- **Spaces** around a cell go, and so do lines without anything in them. Each line keeps the number of cells that it has. Taking one that isn't there stops the action, so check `len(cells)`.
- **A time after the day** has to go first, as in `split(cells[0], " ")[0]`, or `slice(cells[0], 0, 10)` for `2026-07-31T14:05`.

Nothing prevents that somebody adds the same file twice, so the program has to. The `count` above leaves out what was there `before`, and still takes two equal payments from one file. If one of those two was there before, it leaves out both. A `require` stops all of it, so nobody ends up with half a file.

Look at a real file before you write this. In some, the amount has no sign and another column says `Out` or `In`. Without a look at that column everything counts as income, and nothing complains. There can be lines about the account above the names of the columns, so skip lines until those names come by. There can also be a balance below the last payment. A payment that is still pending comes back in the next file, perhaps changed, so leave it out.

For a list with one thing on each line, `split(list, "\n")` is enough.

## Pages

An app has one `page`. Everything on it is worked out again after each change.

| Part | What it shows |
| --- | --- |
| `title "…"`, `heading "…"`, `text "…"`, `label "…"`, `caption "…"`, `badge "…"`, `code "…"` | Text, from large to small |
| `rule` | A line between two parts |
| `fact "Since" format(loan.since, "D MMM")` | A name and a text |
| `metric "Late" loans.count(due < today())` | A name and a whole number, as in 1,500. Each name can be there once. |
| `metric "Worth" loans.sum(cents) decimals 2 unit "€"` | The same for cents, as € 12.50. A unit that is no sign of money comes after it, as in 12.50 EUR or 5 kg. |
| `bar "Used" from 0 to used of limit decimals 2 unit "EUR"` | A part of a whole. From 0, it says both numbers, as in 12.50 / 100.00 EUR. More than the whole fills it, and the numbers next to it are the real ones. |
| `table "What", "Worth":` with `row loan.item, decimal(loan.cents, 2)` inside | [Columns with names](#a-table-with-columns), and a line for each `row` |
| `header:`, `panel:`, `notice:`, `stack:`, `row:`, `grid:`, `split:` | A group of other parts. Use `panel` for one thing in a list, and `notice` for a box with a remark. For two columns, give a `grid:` a `stack:` for each, or a `panel:` with a `stack:` in it. A `split:` is the same for two parts, and puts them below each other on a phone. A `text` stands below what is before it. A short `caption` right after the heading of a panel stands at the end of its line. What is in a `row` stands next to each other. A page with one `panel` that has buttons shows it large and dark, as its one question, unless there is a form too. |
| `tabs:` with `tab "Out":` and `tab "Back":` inside | One of them at a time. Only `tab` goes in `tabs`, also [from a loop](#a-tab-for-each-month). |
| `details "Change it":` | Parts that stay folded until somebody opens them |
| `search "Find a loan":` | A box that hides the parts inside that don't have the typed words. It looks inside groups, `tabs` and `details`. |
| `print "Print the list":` | Its content, with a button that puts only that on paper |
| `copy "Copy the list" list` | A button that puts this text on the clipboard |
| `save "For the accountant" as "loans.csv":` with a `table` inside | A button that gives [a file for a spreadsheet](#a-file-for-a-spreadsheet) |
| `link "Write to them" to "mailto:{friend.email}"` | A link out of the app |
| `notify "Water the {plant.name}."` | Nothing on the page. Whoever it is for [hears about it](#tell-somebody). |
| `Loan(loan)` | Your own `component` |
| `button "Delete" -> remove(loan.id)` | One decision |
| `button "I took it" primary -> take(dose.id)` | The button that matters most. It is filled, like the one of a form. |
| `form "Save" -> lend:` | A decision with fields |

A `search` compares with headings, texts, facts, metrics and all values in a row of a table. `emile` finds `Émile`, and `0612345678` finds `06-12345678`. From five digits on, spaces, dashes, dots, slashes and brackets in a number don't count. Captions, buttons, forms and the names of `details` often say the same for a whole list, so they find nothing. A `badge` only counts for a whole word. So `day` doesn't find `2 days late`, and `late` does. A heading goes away with the last thing under it.

A `details` around a match opens and shows only what matches. It folds again when the box is empty, unless somebody opened it. A `details` in a row or a panel opens too, if it is the only place with the word and at most three things are left. A tab without a match says which one has it, as in “1 in Back”, and leads there.

Which tab is open and what somebody types in a `search` is never stored, and the program can't see it. So looking around is no step in the history or for Undo, and an action can't open a tab. Everything in them counts for drills and agents, folded or not.

Add `tone good`, `warning`, `danger`, `accent`, `muted` or `normal` at the end of a text, fact, metric, bar or group, before the colon of a group. Put `decimals` and `unit` before `tone`. With `tone danger if late > 0`, the part only looks like that while the condition holds, and normal otherwise. This works wherever a tone does, so also for a button and a form. A tone takes one `if` and no `else`. On a `panel` it colours the edge and the heading, on a `notice` all of it.

Bars next to each other with the same whole are a chart, so each says only its own number. So does one whose name or unit has the whole already, as in `bar "Read of 304 pages"`, one that doesn't begin at 0, and one with a whole of 0.

### A tab for each month

Tabs can come from a `for` and stand in an `if`, and a tab can have `tabs` of its own. That lets somebody look through the months without a row that remembers which one.

```shrapnel
component Months():
    let first = date(year(today()), month(today()), 1)
    tabs:
        for back in 0 to 2:
            let month = add_months(first, -back)
            tab format(month, "MMMM"):
                for loan in loans where loan.since >= month and loan.since < add_months(month, 1):
                    text loan.item
        if loans.count(since < add_months(first, -2)) > 0:
            tab "Earlier":
                for loan in loans where loan.since < add_months(first, -2):
                    text loan.item
```

All tabs are worked out after each change, also the closed ones, so twelve months take twelve times the [steps](#what-it-doesnt-have) of one.

### A table with columns

Name the columns after `table`. Each `row` in it has a value for every column, in the same order.

```shrapnel
component Out():
    let out = loans.count(returned: none)
    if out == 0:
        text "Nothing is out."
    table "What", "Who", "Since", "Worth":
        for loan in loans where loan.returned == none by since:
            let friend = friends.get(loan.friend)
            let late = (loan.due ?? today()) < today()
            row loan.item, friend.name, format(loan.since, "D MMM"), decimal(loan.cents, 2) tone danger if late:
                button "It's back" detail loan.item -> give_back(loan.id)
        if out > 1:
            row "Together", "", "", decimal(loans.sum(cents, returned: none), 2) tone accent
```

- **Values** are what fits between the braces of a text. Write `""` for an empty place. A column can also have `""` as its name.
- **Numbers** stand at the right by themselves, when a whole column has only numbers, amounts or percentages. One word after a number counts too, as in `100 g` and `10 pieces`, but `2 lemons` in the first column stays at the left. Empty places and a dash fit in.
- **After the values** comes a `tone`, if there is one. `accent` makes a line bold with a rule above it, for a total. After a colon come the buttons, `details`, `copy`, `save` and links of that row. They stand at the end of its line and need no name of a column. A `badge` isn't one of them, so write its words in a column.
- **In a `table`** only go rows, with `for`, `if`, `let` and `var` around them. Your own `component` can give rows too. A `row:` without values is the group of parts next to each other.
- **Without rows** there is nothing on the page, not even the names. So say with a `text` that there is nothing yet.

A phone shows each row of a table with three or more columns as a small block, with the names of the columns in it. The first words are its name, and the last amount stands next to them. A wide window does that too if the rows need more room than there is, also with the names of the columns on more than one line. A packaged app is at most 760 pixels wide. That fits five columns of any text, or eight with up to 8 letters in each, and less with buttons at the end.

### On paper and on the clipboard

What is in a `print` goes on white paper without its buttons, forms and search boxes. Folded `details` are open there. Rows of a table aren't cut in half. Most browsers put the names of its columns on every page, but an app on a Mac only has them on the first. The dialog of the computer can also save it as a PDF, and the first `title` or `heading` becomes the name of that file.

`copy` takes any text. Start a line with `\n` and a column of a spreadsheet with `\t`. One loop can make the table and the text.

```shrapnel
component Lent(id: Int):
    let friend = friends.get(id)
    var list = "What\tSince\tWorth"
    print "Print for {friend.name}":
        heading "Lent to {friend.name}"
        table "What", "Since", "Worth":
            for loan in loans where loan.friend == id and loan.returned == none by since:
                let worth = decimal(loan.cents, 2)
                row loan.item, format(loan.since, "D MMM YYYY"), worth
                list += "\n{loan.item}\t{loan.since}\t{worth}"
            row "Together", "", "€ {decimal(loans.sum(cents, friend: id, returned: none), 2)}" tone accent
    copy "Copy for a spreadsheet" list
```

Neither is a decision, so nothing is stored. Drills and agents see what is in a `print`, and only the name of a `copy`.

### A file for a spreadsheet

`save` has the name of a button, the name of a file and one `table`.

```shrapnel
component Files():
    let this = year(today())
    save "{this} for your accountant" as "loans-{this}.csv":
        table "Day", "What", "Who", "Worth":
            var total = 0
            for loan in loans where year(loan.since) == this by since:
                let friend = friends.get(loan.friend)
                row loan.since, loan.item, friend.name, decimal(loan.cents, 2)
                total += loan.cents
            row "", "Together", "", decimal(total, 2)
```

- **Only the file has it.** To show the same on the page, put the rows in a `component` without the `table`, and write `table "Day", "What":` with it twice: in the `save` and below it.
- **The table** has `for`, `if`, `let` and `var` around its rows, or a `component` that gives them. A `row` has only its values. The file is made when somebody presses the button, so it can't change a `var` from outside.
- **The name** stands between quotes and ends in `.csv`. If a value in it has something that a computer doesn't take in a name, such as a `/`, that is left out.
- **Amounts** have no commas between thousands there, so `decimal(125000, 2)` is `1250.00`. A day is `2026-12-20`. Write both in the `row` itself. An amount from a `let` above the `save` still looks as it does on the page.
- **`with ";"`** after the name puts a `;` between the columns, and `1250,00` for that amount. A spreadsheet in Dutch, German or French opens such a file right away, and shows one with commas as a single column. Leave it out for a program that reads the file, unless its maker asks for it.
- **A text that begins with `=`, `@`, `+` or `-`**, also after a space, gets a `'` in front, because a spreadsheet would work it out. Numbers and phone numbers don't. `read_csv` leaves that `'` where it is.

A browser downloads the file. A packaged app puts it in Downloads, next to one with the same name. A static page from `frag page` has the one from when it was made. The file is UTF-8 with a mark at the start, and has the names of the columns also without rows. It is no decision, so nothing is stored. Whoever can see the button can have the file, agents too, and a drill can [look inside](#drills).

A file has 1,000,000 [steps](#what-it-doesnt-have) for itself, and 8 MB. `frag check` makes each one with the seed and says how many it took, and `hunt` tries them as well.

### Tell somebody

Put a `notify` where the page knows that somebody has to hear about something. When it is there for them and wasn't a moment ago, they get a notification. That works for what is due and for what somebody else did.

```shrapnel
app Plants

table plants { id: Int, name: Text, next: Date, by: Text }

pub(web) spark add(name: Text, next: Date) needs plants.write:
    plants.insert(name: name, next: next, by: me())

pub(web) spark water(id: Int) needs plants.write:
    plants.update(id, next: today() + 7)

page "Plants":
    for plant in plants where plant.next <= today() and plant.by == me():
        notify "Water the {plant.name}."
    for plant in plants:
        text "{plant.name}, {plant.next}"
        button "Watered" -> water(plant.id)
    form "Add" -> add:
        field name "Name"
        field next "Next"

drill "Only Ada hears of her fern, on the day itself":
    today 2026-03-01
    me "Ada"
    human add("fern", 2026-03-03)
    expect not notifies "Water the fern."
    today 2026-03-03
    expect notifies "Water the fern."
    me "Bo"
    expect not notifies "Water the fern."
    me "Ada"
    human water(1)
    expect not notifies "Water the fern."
```

- **It is no action.** It stands on the page, and the `if` or `for` around it says when and for whom. Without [`me()`](#who-does-it) it is for everybody. An action can't notify, so let it change a row that the page looks at.
- **Each text once.** The same text comes again only after it was gone from the page. So `notify "{late} late"` comes for every new number, and `notify "Something is late."` once. Up to 20 count at a time.
- **With the page open,** somebody presses **Get notifications** at the bottom once. Then their browser shows one while they look at something else. Until then the name of the tab has a number, as in `(1) Plants`. With the page in front of them, it says it there. A browser only offers this at an address with HTTPS and on the computer itself, and phones hardly do.
- **With the page closed,** `frag serve --notify` [runs a command of yours](hosting.md#tell-people-who-arent-there) that sends a mail or a message.
- **A packaged app** shows one as long as it is open, also behind other windows. Nothing runs once it is closed.

A drill sees them with `expect notifies` and the whole text, and `frag look` lists them. They are no decision, so nothing is stored.

### Links out of the app

```shrapnel
component AskBack(loan: loans):
    let friend = friends.get(loan.friend)
    link "Look it up" to "https://example.com/search?q={loan.item}"
    link "Ask for it back" to "mailto:?subject={loan.item}&body=Hi {friend.name},\n\nDo you still have it?"
```

An address starts with `https://`, `mailto:` or `tel:`, and opens in the person's own browser, mail or phone. What is in the braces can have spaces, a `&` or a `?`. A row can also hold the whole address, as in `link "Their site" to client.site`, where `example.com` is enough. If there is no address, only the words are there and nobody can press them.

An address on the web that is always the same goes after `external`, as in `link "Help" external "https://example.com/help"`.

### Buttons and forms

A button and a form take `detail "…"`, `confirm "Delete it?"` and `tone danger` in any order, all before the `->`. A button can be `primary` too. Do that for one on a page, or for one in each panel of a list. Nothing else changes with it. Two buttons can have the same label, so say which row they are about in the `detail`. The history shows it too, so that ten times “Paid” can be told apart. For a form it also shows what somebody filled in. If the `detail` of a form is the same as the heading of its panel, the page shows it once.

Beside the button that goes on, a `confirm` has one that says “Cancel”, or “Go back” if the question or the label has the word cancel in it.

In a list that people tick off, keep the row and change what it says. If it goes away, the next one comes under their mouse, and a quick press there [does nothing](screens.md#what-a-press-does).

### Fields of a form

The spark decides the type of each field. Give every parameter either a `field` or a `bind`, which people can't see or change. Nothing else goes in a form. To show a field only sometimes, put an `if` around the whole form and write a form for each side.

```shrapnel
pub(web) spark change(loan: Int, item: Text, friend: Int, cents: Int, due: Date?):
    needs loans.write
    let person = friends.get(friend)
    loans.update(loan, item: trim(item), friend: person.id, cents: cents, due: due)

component Change(loan: loans):
    details "Change {loan.item}":
        form "Save {loan.item}" -> change:
            bind loan = loan.id
            field item "What" default loan.item
            field friend "Who has it" from friends show name default loan.friend
            field cents "Worth" decimals 2 default loan.cents
            field due "Due back" default loan.due
```

| After the label | For | What it does |
| --- | --- | --- |
| `default today() + 14` | Any field | What the field starts with. If it is none, the field starts empty. |
| `optional` | `Text` | It may stay empty, which gives `""` |
| `decimals 2` | `Int` | People type 12.50 or 12,50, and the spark gets 1250. 1,234 is a thousand. The field shows what was read, and something unclear such as 1.234 gets a message. |
| `lines 4` | `Text` | A bigger box |
| `suggest loans.item` | `Text` | People type anything, or pick a text that this column has |
| `suggest loans(back: none).item` | `Text` | Only those of some rows |
| `file csv, txt` | `Text` | People choose a file, and the spark gets [its text](#the-text-of-a-file) |
| `from friends show name` | `Int` | Pick a row. The spark gets its ID. |
| `from friends(active: true) show name, city` | `Int` | Only some rows, with two columns in the list |

In a field for an `Int`, 1,234 is a thousand too, and 12,5 gets a message.

A field with a type like `Date?` or `Text?` may stay empty by itself, and the spark gets `none`. Every other field has to be filled in. A field is an `Int`, `Text`, `Bool`, `Date`, `Time`, `DateTime` or an enum.

Two buttons may do the same, and the same form can be on a page twice, also with another `detail` or `confirm`. Two forms with different names or fields can't offer the same decision, and neither can a form and a button. People can send anything in a field, so give each a fixed value that differs, as in `bind kind = Kind.Book`, or write an action of its own for the button. `frag check` doesn't see it if that only happens with other rows or on another day, so let a drill go there.

A list of rows is in the order of what it shows, the first column first. So `from rates show percent, name` goes from 0 to 21. An enum is in the order you declared it, and people choose from [its words](#words-for-the-values-of-an-enum). Without those, they see `VeryLarge` as Very Large. Keep the choices in a table if people should be able to add one.

Use `suggest` where people write the same word again, such as who has it, a shop or a category. A new one needs no form of its own: what they type is there the next time. Each text is in the list once, also if somebody wrote it with a capital, in the order of the alphabet. If there are more than 500, it has the newest. One with more than 100 letters or a second line isn't in it. Who gets the form can read them all, so where each person sees only their own rows, suggest only those too, as in `suggest votes(who: me()).dish`. Use `from` if the word is a row of its own, with more columns or a new name later.

After somebody sends a form, its fields start with their defaults again. If there is something to fill in, the cursor waits in the first field for the next entry. Whoever is faster than a slow connection can send that one too. It waits for its turn, and if the one before it is refused or somebody else changed the page, it asks first. A `details` around it folds again, unless what they just added stands in it, as in a list of remarks with a form below.

What somebody sends can have 60 KiB, all fields together, or 640 KiB in an app that [takes a file](#the-text-of-a-file). How many letters that is depends on the text: a quote, a new line or an é counts for two, and a Chinese letter for three. If it is more, the page says how many of their letters fit.

See [screens](screens.md) for components, revisions and what an agent sees.

### The text of a file

```shrapnel
table payments { id: Int, line: Text }

pub(web) spark add_file(content: Text):
    needs payments.write
    for cells in read_csv(content):
        payments.insert(line: join(cells, " "))

component AddPayments():
    form "Add the payments" -> add_file:
        field content "The file from your bank" file csv, txt
```

After `file` come the endings that somebody can choose. They press a button or drop the file on the page. The page reads it once and shows its name, how many lines it has and the first one. Only its text is sent. It can be UTF-8, UTF-16 or Windows-1252, and each line ends in `\n`. For the spark, a drill and an agent it is a `Text` like any other, so a drill says `human add_file("2026-12-01;12.50\n")`. [`read_csv`](#read-a-file-or-a-pasted-list) gives the cells of each line. Nothing reads JSON. With `lines 8` the text goes into a box, where somebody can also paste or repair it.

Excel files, PDFs and pictures have no text that a page can read. Ask people to save a spreadsheet as CSV.

A program with such a field takes 640 KiB at once. Tell people that a file can have up to 500 KB, about 2,500 payments. A page made with `pack` and `frag play` have 256 KiB for all steps of a run together.

The text stays in the history for good, also after somebody deletes the rows that came from it. History, Undo and drafts only say how many lines it had. So ask for a file with no more in it than the app needs.

## Drills

A drill is a test that runs with `frag test`, with `check`, before an app is packaged, and once on somebody's computer when they open a new package. `frag test` takes files and folders. Each one starts from the seed, and its steps must be on the page at that moment.

| Step | What it does |
| --- | --- |
| `human lend("Dune", Kind.Book, 1, 0, none)` | Somebody uses the button or the form. Fields can be named: `human remove(loan: 1)`. |
| `agent publish(1)` | An agent does. A draft then waits. |
| `me "Maya"` | From here on, `human` steps are by Maya, and what is expected is on her page. Before it, that is `Human`. An `agent` step is by `Agent`. |
| `call start("acme", none)` | A terminal or a device [calls](#called-by-its-name) an action or a function that is `pub(cli)` or `pub(http)`. It needs no button. |
| `human undo`, `human redo` | Somebody presses [Undo or Redo](sessions.md#undo-and-redo). What they decided before that counts, if it changed a row. |
| `expect undo`, `expect not undo` | There is something that this person can undo, or there isn't. The same goes for `redo`. |
| `today 2026-07-31` | It is 9:00 on that day from here on. |
| `now 2026-07-31T14:05` | It is that moment from here on. Add seconds as in `2026-07-31T14:05:30`. An action sees them, and on a page `now()` goes by the minute. |
| `given loans(id: 1, item: "Dune", …)` | The drill begins with this row. What the seed has in that table isn't there. [More about rows](#what-a-drill-starts-from). |
| `given no loans` | The drill begins without any row in that table. |
| `for hour in 0 to 23:` | The steps below it, once for each number. [More about loops](#a-loop-in-a-drill). |
| `expect "Late" == 1` | The metric with that name, or the length of that `bar`. Write cents as they are stored, so `1250` for 12.50. |
| `expect "Since" == "1 March 2026"` | A fact or a column with that name says this, or a row of a table that begins with it. If there are more of them, one is enough. |
| `expect "Dune with Maya"` | The page says this somewhere: in a text, a heading, a badge, a fact, a table, a button, its question or the name of a field. Capitals count. |
| `expect not "Dune"` | It says this nowhere. This doesn't go with `==`. Here, a number without decimals or a unit has no comma, so write `1500` for 1,500. Of `88 / 304` at a bar, only the 88 counts, unless you write both. |
| `expect says "2 of your things"` | The [`say`](#say-what-came-of-it) of the last decision has these words. `expect not says` for the opposite. |
| `expect saves "loans-2026.csv"` | The page has [a file](#a-file-for-a-spreadsheet) with this name, and it can be made. Add `with "2026-03-01,Dune,Maya,12.50"` for a whole line of it, as it is in the file. A `DateTime` is `2026-03-01 09:00` there. `expect not saves` for the opposite. |
| `expect notifies "Water the fern."` | The page [notifies](#tell-somebody) this person of exactly that. `expect not notifies` for the opposite. |
| `expect give_back(1)` | The page offers this to a person, with these values. A form needs one for every field, also after `expect not`. |
| `expect not give_back(1)` | It doesn't, for instance because the button is gone. A value that a field refuses, such as an empty text, also makes this true, so give it good ones. |
| `human lend(…) expect blocked "That day has passed."` | A `require` stops it, with this whole sentence. A part of it isn't enough, as it is for `says`. A mistake in the app, such as reading a row that isn't there, is no rule and can't be expected. `human undo expect blocked "…"` works too, but `expect not undo` needs no words. |
| `call check("4711") expect gives true` | What was called gives this back. |
| `expect has(1) == ["Dune"]` | A function gives this for the rows of now, also one without a `pub`. |
| `approve`, `reject "…"`, `expect pending`, `expect stale`, `expect clear` | For [drafts](sessions.md#test-a-conversation). |

`frag check app.shr` runs them too, for one program. If it is fine, it says so in two or three lines: how many drills passed, how many of the 1,000,000 [steps](#what-it-doesnt-have) its page and the heaviest action of its drills take, and what to look at. With [`me()`](#who-does-it), that is the largest page it finds, and it says whose. If not, it names every mistake that it can find in one go, each with its line and column, or every drill that fails. So repair them all before you run it again. `--json` gives the same for a program to read, and lists what is in the app. In a folder with one program, or with an `app.shr`, all commands take that one if you name none.

### A loop in a drill

```shrapnel
drill "A book for each day":
    for day in 1 to 7:
        today 2026-07-10 + day
        human lend("Book {day}", Kind.Book, 1, 100 * day, 2026-07-10 + day)
        expect "Late" == day - 1
        expect "Book {day} with Maya"
    for title in ["Dune", "Emma"]:
        human lend(title, Kind.Book, 2, 0, none)
```

It goes over numbers, days or a list, and both ends are part of it. In the loop you can calculate with the name in the arguments, after `today` and `now` and after `==`, and put it between braces in what you expect. If a step fails, the message says in which round, as in `step 12 with day = 3`.

For values that belong together, go over a list of a `struct`, as in `for one in [Pick { who: "Ana", what: "Dune" }, …]:` with `one.who`. A loop in another one can have nothing to do in some of its rounds, as in `for away in home + 1 to 4:` for all pairs of four teams.

A drill does up to 1,000 steps this way, and each of them draws the page. An app runs its drills when somebody opens a new package, so keep loops as short as the test allows.

`repeat("2026-12-01;12.50\n", 2500)` is a long text without a loop. One step takes up to 60 KB, or up to 500 KB if the program has a field for a [file](#the-text-of-a-file).

### What a drill starts from

A drill starts with the rows of the seed. If a test takes other ones, name them on top, before anybody does something.

```
drill "Nobody can borrow a book that is out":
    today 2026-03-01
    given friends(name: "Maya")
    given loans(item: "Dune", kind: Kind.Book, friend: 1, cents: 0, since: 2026-02-01)
    expect "Dune with Maya"
```

The first `given` for a table takes away what the seed has there, and each one adds a row. The other tables keep the rows of the seed. Leave out what can be none and what has a default. Without an `id`, the first row gets 1 and the next one a number more. The values are fixed, so write a day and not `today()`. In a `for` they can use its number, as in `given friends(name: "Friend {n}")`. An [`always`](#a-rule-that-always-holds) has to hold for these rows too.

Without `today` or `now`, it is 9:00 on 1 January 2026. `random` gives the same numbers each time a drill runs, and a step can't choose them. Expect something that is right for any number. A step can't ask which row was drawn either. Expect what holds for each of them, such as what follows on an answer that is always wrong, or begin with so few rows that only one can come.

An action has to be on the page of whoever does it, as in [the drill with a boss](#who-does-it). If somebody shouldn't have the button, write `expect not agree(1)`. `expect blocked` is for one that is offered and then stopped by a rule.

A drill can't see what a field begins with, what `copy` copies, or how the page looks. It can't begin with rows from an earlier version either. For those, use [`hunt`](hunt.md#start-from-a-real-session) with somebody's data.

### A drill for a fuse

A drill can also start a [`fuse`](#an-agent-that-waits-for-you) and play everybody that it waits for. Nothing is sent, no model is asked, and the app needs no page. If [the fuse is on a page](#a-fuse-on-a-page), a drill presses its buttons instead.

```shrapnel
app Desk

table tickets { id: Int, title: Text, owner: Text }
struct Pick { name: Text }
enum Problem { NoTitle }

signal Model.suggest(title: Text) -> Pick
signal Review.approve(name: Text) -> Bool
signal Mail.tell(owner: Text, title: Text)

wire Model.suggest = model "Pick a teammate."
wire Review.approve = approval
wire Mail.tell = preview

pub(cli) fn open(name: Text) -> Int:
    return tickets.count(owner: name)

pub(cli) fuse assign(title: Text):
    needs tickets.write, Model.suggest, Review.approve, Mail.tell
    fails { Problem }

    if trim(title) == "":
        fail Problem.NoTitle

    pick <- Model.suggest(title)
    ok <- Review.approve(pick.name)

    if ok:
        tickets.insert(title: title, owner: pick.name)
        emit Mail.tell(owner: pick.name, title: title)

drill "Maya gets it once somebody agrees":
    start assign("Fix login")
    expect waiting Model.suggest(title: "Fix login")
    crash
    reply Pick { name: "Maya" }
    expect waiting Review.approve(name: "Maya")
    approve
    expect emits Mail.tell(owner: "Maya", title: "Fix login")
    expect done
    expect open("Maya") == 1

drill "Nothing happens when somebody says no":
    start assign("Fix login")
    reply Pick { name: "Maya" }
    reject
    expect denied
    expect open("Maya") == 0

drill "It needs a title":
    start assign("  ")
    expect failed Problem.NoTitle
```

| Step | What it does |
| --- | --- |
| `start assign("Fix login")` | Starts the fuse. It runs until it needs an answer or is done. |
| `expect waiting Model.suggest(title: "Fix login")` | It waits for this answer, and asked with these values. |
| `reply Pick { name: "Maya" }` | The answer, of the type after the `->` of the signal. `reply Model.suggest Pick { … }` also checks who is asked. |
| `approve`, `reject` | What a person says to a signal with `= approval`. |
| `crash` | The computer stops here. The fuse starts over from its journal and has to come to the same question. |
| `expect emits Mail.tell(owner: "Maya", title: "Fix login")` | It sent this. |
| `expect done` | It is finished. |
| `expect failed Problem.NoTitle`, `expect denied` | It stopped with a `fail`, or because a person said no. |

`for`, `me`, `today`, `now` and `expect open("Maya") == 1` work here too. Whatever starts later finds the rows that the fuse before it left.

## A rule that always holds

A `require` guards one action. An `always` guards the rows, whatever changed them.

```shrapnel
always "Nothing is worth less than nothing":
    loans.count(cents < 0) == 0

always "Nobody has more than five things":
    for friend in friends:
        expect loans.count(friend: friend.id, returned: none) <= 5
```

Write one condition, or lines with `for`, `let` and `if` that `expect` something of each row. It only reads. Each drill checks it after every step that changes something, [`hunt`](hunt.md) looks for a way to break it, and [`upgrade`](upgrades.md) checks it on the rows that people have.

It is a test, so it doesn't stop anybody in the app itself. Where a person can get it wrong, write a `require` as well, with words that say why.

## Common mistakes

`frag check` says what to write for nearly all of these, and for many more words of other languages.

| If you would write | Write |
| --- | --- |
| `price: Money`, `12.50` | `cents: Int`, `1250`, and show it with `decimal(cents, 2)` |
| `f"Hi {name}"`, `'Hi'` | `"Hi {name}"`, `"Hi"` |
| `enum Kind { DvdBox = "DVD box" }`, or a function with an `if` for each value | `enum Kind { DvdBox "DVD box" }` |
| `name: String`, `names: Text[]` | `name: Text`, `names: Vec<Text>` |
| `spark pay(loan: loans)`, `friend: friends` in a table | `spark pay(id: Int)`, `friend: Int` |
| `fn pay(id: Int) -> Void:` | `fn pay(id: Int):` |
| `if add("Dune") > 0:`, where `add` changes a table | `let id = add("Dune")`, then `if id > 0:` |
| `loans.where(…)`, `.filter(…)`, `.sort(…)` | `for loan in loans where … by …:` |
| `names.sort()`, `sort(names)` | `sorted(names)` |
| `Counter(words).most_common(10)` | `slice(tally(words), 0, 10)` |
| `"=" * 20` | `repeat("=", 20)` |
| `loans.find(1)`, `loans.first(item: "Dune")` | `loans.get(1)`, `loans.find(item: "Dune")` |
| `actor()`, `current_user`, `whoami()` | `me()` |
| `friends.find(name: me()) ?? friends.insert(name: me())` | [A function](#who-does-it) that looks for the row and adds it if there is none |
| `for loan in loans if not loan.paid order by due:` | `for loan in loans where not loan.paid by due:` |
| `loans.count(paid == false and cents > 10)` | `loans.count(paid: false, cents > 10)` |
| `loans.count(month(since) == 3)` | `loans.count(since >= 2026-03-01, since < 2026-04-01)` |
| `a ? b : c` | `if`, with a `var` or a function for the result |
| `due or today()`, `due.unwrap_or(…)` | `due ?? today()` |
| `null`, `nil`, `Some(x)` | `none`, `x` |
| `fail "Too many."`, `throw` | `require count < 4 else "Too many."` |
| `alert("Saved.")`, `print("Saved.")`, `return "Saved."` | `say "Saved."` |
| `command start(…):`, `sys.argv[1]` | `pub(cli) spark start(project: Text):` |
| `sys.stdin.read()` | `pub(cli) fn count(text: Text) -> Int:`, which gets what is piped in |
| `route POST "/check":` | `pub(http) spark check(code: Text) -> Bool:` |
| `tone late ? danger : normal` | `tone danger if late > 0` |
| `if loan.due:` | `if loan.due != none:` |
| `&&`, `\|\|`, `!paid` | `and`, `or`, `not paid` |
| `due + 7.days`, `add_days(due, 7)` | `due + 7` |
| `minutes(now() - started)` | `now() - started` |
| `due.year`, `name.length`, `name.lower()` | `year(due)`, `len(name)`, `lower(name)` |
| `name[0]`, `names[-1]`, `names[0:3]` | `slice(name, 0, 1)`, `last(names)`, `slice(names, 0, 3)` |
| `date("2026-07-31")`, `"2026-07-31"` | `2026-07-31` |
| `date(text)`, `parse_date(text)` | `read_date(text)`, or `read_date(text, "D-M-YYYY")` |
| `float(text)`, `to_cents(text)` | `read_decimal(text, 2)` |
| `csv.reader(text)`, `split(line, ",")` | `for cells in read_csv(text):` |
| `date.today()`, `datetime.now()` | `today()`, `now()` |
| `9:30`, `2pm` | `09:30`, `14:00` |
| `format(due, "d MMM yyyy")` | `format(due, "D MMM YYYY")` |
| `if late: pay(id)` on one line | A new line after the colon |
| `total++`, `let mut total` | `total += 1`, `var total` |
| `int total = 0` | `var total = 0`, or `let` if it stays the same |
| `names.push(name)` | `names += [name]` |
| `for i in 0..7`, `while` | `for i in 0 to 6:`, with both ends, and `break` |
| `for i, loan in enumerate(loans)` | `for loan in loans:`, and `place += 1` with a `var` |
| `loans[:3]`, `loans.take(3)` | `for loan in loans by since limit 3:` |
| `id // 2` | `id / 2`. Everything after `//` is a comment. `frag check` warns about one that looks like this. |
| `const LIMIT = 20` | `fn limit() -> Int:` with `return 20` |
| `done: Bool default false` | `done: Bool = false`, in a table |
| `button "Copy" -> copy_to_clipboard(list)` | `copy "Copy" list` |
| `button "Export" -> export()`, `to_csv(loans)` | `save "Export" as "loans.csv":` with a `table` inside |
| `link "Mail" to "{friend.email}"` | `link "Mail" to "mailto:{friend.email}"` |
| `text loans.count()` | `text "{loans.count()}"` |
| `table loans:`, `columns:`, `th "What"` | `table "What", "Worth":`, with `for loan in loans:` and a `row` inside |
| `button "Delete" -> remove(1) confirm "Sure?"` | `button "Delete" confirm "Sure?" -> remove(1)` |
| `insert(id: loans.count() + 1, …)` | `insert(…)`. After a delete, a count can be an ID that is taken. |

## What it doesn't have

Know these before you choose it for an app.

- **Actions that start by themselves.** Rows only change when somebody or something acts. A page can [`notify`](#tell-somebody) people of what is due, as long as the app is open or a host with `--notify` runs.
- **A page that remembers.** There is no chosen day, filter or page number. Use [a tab for each](#a-tab-for-each-month), `details` and `search`, or keep the choice in a row of a table with one row.
- **A chart or a calendar.** There are tables with columns, panels, metrics and bars.
- **A table that somebody can sort or type in.** The program gives the order with `by`. A `details` at the end of a row can hold a form for it.
- **Pictures and attached files.** A part of a page can go on paper or into a PDF with `print`, a text to the clipboard with `copy`, and a table into a file with `save`.
- **Grouping rows.** Go through the groups yourself, as in the example below. For a table with a row for each category and a column for each month, name both, as in `payments.sum(cents, month: month, category: kind.id)` with a column that has the first day of the month. That is quick with many rows too, so there is no need to pack two values into one number. `tally` counts the items of a list.
- **`while` and functions that call themselves.** A `for` goes through a list, the rows of a table, or from one number or day to another, and `break` ends it early.
- **Numbers with decimals.** Store the smallest unit in an `Int`.
- **Patterns in text.** Text can be split, cut, replaced and searched for a part.
- **Dates with names of months.** `read_date` reads `31-07-2026` with a pattern, and not `31 July 2026`. A field of type `Date` shows a day the way the person's computer does.
- **Time zones.** When the clocks change, `now() - started` is off by that hour.
- **The network and files.** A page or a spark can't reach them. Others can [call the app](calls.md), a form or a terminal can give it [the text of a file](#the-text-of-a-file), and a `link` opens a site in the browser. A [fuse](workflows.md) can ask its host for something.
- **Much work at once.** An action or a page stops after 1,000,000 small steps, which is about 100,000 rows once. In a drill, and with `frag play` and `frag call`, the message names the line that takes most of them. Whoever uses the app only hears that it was too much. `frag check` warns when the page or an action of a drill takes more than a tenth, because people have more rows than a drill. It also stops at a list of more than 8 MB, or when it saves or shows more than 16 MB of text, some 160,000 new rows or 60,000 buttons. A call [from a terminal](calls.md#what-is-piped-in) has more room.

```shrapnel
page "Lent each month":
    let first = date(year(today()), month(today()), 1)
    for back in 0 to 5:
        let month = add_months(first, -back)
        fact format(month, "MMMM YYYY") decimal(loans.sum(cents, since >= month, since < add_months(month, 1)), 2)
```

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

Both use `table`, `struct`, `enum`, `fn`, `if`, `else`, `for`, `component`, `example` and `expect`. Everything in the reference above works in both. Use `import helpers` for a sibling `helpers.shr` containing functions, components and types. A `shard` is a piece of a [saved run](recovery.md), so reusable UI stays a `component`.

See a [working form](../src/templates/inbox.shr), [compiler queries](inspection.md), [browser controls](browser.md) and the [reference for types, permissions and providers](workflows.md#language-reference).
