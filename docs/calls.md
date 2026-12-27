# Call an app from a terminal, a device or a script

A page offers buttons. A terminal, a sensor, a keypad or a script calls an action by its name. Write who may do that in front of it, and the app needs nothing else around it: no script with `curl`, and no server of your own.

| Write | Who can call it |
| --- | --- |
| `pub(cli) spark start(…):` | A person in a terminal, as `./hours start acme` |
| `pub(http) spark check(…) -> Bool:` | A device, a script or an agent, with `POST /call/check` |
| `pub(cli, http) fn day(…) -> Vec<Total>:` | Both. A function only reads, so nothing is stored of it. |
| `pub(web, cli) spark add(…):` | The page has it too. |

A called action needs no button. An app that only does things in a terminal needs no `page` either. The same rules, steps, clock, history, undo, replay, reports and updates go for a call as for a button.

```shrapnel
// Keeps the hours you work, per project.
app Hours

table spans { id: Int, project: Text, began: DateTime, ended: DateTime?, note: Text = "" }
struct Total { project: Text, minutes: Int }

fn end(at: DateTime):
    needs spans.write
    for span in spans where span.ended == none:
        require at >= span.began else "{span.project} only started at {format(span.began, "HH:mm")}."
        spans.update(span.id, ended: at)
        say "Stopped {span.project} after {at - span.began} minutes."

// Start the clock for a project, and stop what is running
pub(cli) spark start(project: Text, at: DateTime?, note: Text?):
    needs spans.write
    end(at ?? now())
    spans.insert(project: lower(project), began: at ?? now(), note: note ?? "")
    say "Started {lower(project)}."

// Stop the clock
pub(cli) spark stop(at: DateTime?):
    needs spans.write
    require spans.count(ended: none) > 0 else "Nothing is running."
    end(at ?? now())

// The minutes of each project on a day, or today
pub(cli, http) fn day(day: Date?) -> Vec<Total>:
    let which = day ?? today()
    var totals: Vec<Total> = []
    var last = ""
    for span in spans where date(span.began) == which by project:
        if span.project != last:
            last = span.project
            var minutes = 0
            for other in spans where other.project == last and date(other.began) == which:
                minutes += (other.ended ?? now()) - other.began
            totals += [Total { project: last, minutes: minutes }]
    return totals

drill "The next project stops the one before":
    now 2026-07-31T09:00
    call start("Acme", none, "wireframes")
    now 2026-07-31T10:30
    call start("garden", none, none)
    expect says "Stopped acme after 90 minutes."
    now 2026-07-31T10:45
    expect day(none) == [Total { project: "acme", minutes: 90 }, Total { project: "garden", minutes: 15 }]
    call stop(2026-07-31T10:00) expect blocked "garden only started at 10:30."
```

A page only offers rows that are there. Whoever calls can name any row, so begin with `require jobs.count(id: id) > 0 else "There is no job {id}."` Without it, `jobs.get(id)` of a row that isn't there counts as a mistake in the app.

## In a terminal

While you write it, `frag run` does what a finished command does.

```sh
frag run hours.shr start acme fix the door --at 09:00
frag run hours.shr day --data try
```

The rows stay in `.shrapnel`, in the file that `frag serve` uses too, or in the folder after `--data`. They move along when you change the program. `me()` is `"You"`, and `--me Ana` does it as Ana, by the name on [her key](hosting.md#keys-and-links). If a drill fails, nothing else happens, and you see which one.

`desktop` makes one file of it that needs nothing else, for the computer that it runs on.

```sh
frag --app hours.shr desktop --out hours
```

It is five in the afternoon here.

```text
$ ./hours start acme fix the door --at 09:00
Started acme.
$ ./hours start garden --at 10:30
Stopped acme after 90 minutes.
Started garden.
$ ./hours day
acme     90
garden  390
$ ./hours stop 10:00
garden only started at 10:30.
$ ./hours undo
Took back: start · project: garden · at: 2026-07-31 10:30
$ ./hours day --json
{"gives":[{"minutes":480,"project":"acme"}],"ok":true,"said":[]}
$ ./hours --help
Keeps the hours you work, per project.

  start PROJECT [AT] [NOTE…]  Start the clock for a project, and stop what is running
  stop [AT]                   Stop the clock
  day [DAY]                   The minutes of each project on a day, or today

  undo     Take back what was done last in a terminal
  redo     Do it again
  history  What happened so far
```

`--help` goes on with the options. What it says of a command is the comment right above it, and the first lines are the comment above `app`. `./hours start --help` tells more about one.

An app with a page is a window and a command at once. `./tab` opens the window, and `./tab add 30 pizza` adds to the same rows. That works while the window is open, which then shows it. For `Tab.app` the command is `Tab.app/Contents/MacOS/Tab`. To write only `hours`, put the file in a folder that your terminal looks in, such as `~/.local/bin`. The rows are in [the folder of the app](desktop.md#package-the-app).

### What to type

- **Words go to the parameters in their order.** The last one takes the rest of them if it is a `Text` or a `Vec`, so `fix the door` needs no quotes. A list by its name is `--tag a --tag b`.
- **`--at 10:00` or `--at=10:00` gives one by its name.** For `due_by` write `--due-by`. After `--` every word is a value, also one that begins with a dash.
- **A parameter with `?` can be left out,** and is none then. It only gets a word if there are enough for those that have to be there, and if the word could be one. So `start acme call Jo` knows that `call` is no time. A parameter has no default. Write `at ?? now()` in the program.
- **A `Bool` only has a name:** `--done`, or `--no-done`. Without either it is false.
- **A `Date`** is `2026-07-31`, `today`, `tomorrow` or `yesterday`. A `Time` is `14:05`. A `DateTime` is `"2026-07-31 14:05"`, or `14:05` for today.
- **An `enum`** is its name or [its words](syntax.md#words-for-the-values-of-an-enum), in any capitals. An amount is a whole number, such as `1250` for 12.50. `none` stands for no value.

### What is piped in

A last `Text` that has to be there and that nobody typed is read from standard input. For any other `Text`, write `-` in its place.

```shrapnel
app Count

struct Sizes { lines: Int, words: Int }

// Counts the text that is piped in
pub(cli) fn count(text: Text) -> Sizes:
    var words = 0
    for word in split(replace(text, "\n", " "), " "):
        if word != "":
            words += 1
    return Sizes { lines: len(split(trim(text), "\n")), words: words }

drill "Counting":
    expect count("a b\nc\n") == Sizes { lines: 2, words: 3 }
```

```text
$ printf 'one two\nthree\n' | ./count
lines  2
words  3
```

An app that does one thing and has no page needs no name for it, so this is `./count` and not `./count count`. The text comes in as it is, also with the new line at its end. It has to be UTF-8.

A call from a terminal has more room than a page: a text of 64 MB, 200,000,000 steps and 1,000 sentences. Counting the words of 20 MB takes about a second. All of what an action is given stays in its history, so let a function do what only needs an answer.

### What it prints, and how it ends

It prints what the action said, and then what it gives back. A text comes as it is, a list line by line, and a `struct` in columns, or on lines of its own if it is only one. With `--json` it is `{"ok":true,"said":[…],"gives":…}`. Nothing else goes to standard output.

| It ends with | When | Standard error says |
| --- | --- | --- |
| 0 | It worked | |
| 1 | A rule stopped it, or something went wrong | Why |
| 2 | Somebody called it the wrong way | What would have been right |

`undo`, `redo` and `history` come with every app that keeps rows, unless it has an action of that name. `undo` takes back what was done last, if that was in a terminal. If somebody did it on the page, it says what that was and leaves it alone, so a script or an agent never takes back what a person did there. `undo --page` does it anyway. The page can undo both. `--data DIR` uses the rows of another folder, and `--version` prints the release.

If the program itself has a mistake, `frag run` prints the line where it went wrong. A packaged app only says that it is a mistake in the app, keeps the rows as they were and saves [a report that runs](desktop.md#get-the-report).

`frag call` is something else. It calls an action of a [workspace](workspaces.md), or starts a [fuse](workflows.md).

## With a request

`frag serve` answers at `/call/` and the name. This is a spark for a keypad at a door.

```shrapnel
// Whether this code opens the door
pub(http) spark check(code: Text) -> Bool:
    needs tries.write
    require len(code) < 9 else "A code has up to 8 digits."
    for known in codes where known.code == code:
        tries.insert(name: known.name)
        return true
    tries.insert(name: "")
    return false
```

While you write it, `--demo` lets everybody on this computer in, without a key.

```sh
frag --app door.shr serve --demo
curl http://127.0.0.1:7316/call/check -H "Authorization: Demo device" -d code=4711
```

With [the keys of members](#a-key-for-a-device), these four are the same.

```sh
curl http://127.0.0.1:7316/call/check -H "Authorization: Bearer $KEY" --json '{"code":"4711"}'
curl http://127.0.0.1:7316/call/check -H "Authorization: Bearer $KEY" -d code=4711
curl -X POST "http://127.0.0.1:7316/call/check?code=4711&key=$KEY"
curl -X POST "http://127.0.0.1:7316/call/check?code=4711&key=$KEY" -H 'Accept: text/plain'
```

The first three get `{"ok":true,"said":[],"gives":true}`, and the last one `true`. There is no step number to know, and no page to read first. It runs on the rows of now, one after the other.

- **What it takes** goes as JSON, as a form or in the address. JSON has the values [as in a seed file](syntax.md#types), so a code is `"4711"`. A number for a `Text` becomes its digits, so a sensor can send `21.5` and `read_decimal(value, 1)` makes 215 of it. In a form and in an address you write them as in a terminal. What can be none can be left out, also inside a struct. `tag=a&tag=b` is a list with two.
- **What it doesn't take is refused,** so that a misspelled name can't go unnoticed. A service that sends the same to everybody can't leave anything out. Give it an address with `extra=ignore`, such as `/call/paid?extra=ignore`. Then an `id` in what it sends is left out as well, unless the action takes one. An `id` in the address and the header still count.
- **A function also answers `GET`,** such as `GET /call/day?day=today`. An action needs `POST`, because opening an address shouldn't change anything.
- **Send an `id`** if a request can come twice, as from a device that tries again when it hears nothing. The same `id` with the same values counts once and gets the same answer. It has up to 48 letters, digits, dots, dashes and underscores. The header `Idempotency-Key` does the same.
- **A key in the address** ends up in logs and in the history of a browser. Use the header if the device can send one.
- If the action itself takes an `id` or a `key`, that word is the action's. Use the headers then.

| Status | `error` says |
| --- | --- |
| 200 | |
| 400 | Which value is missing or wrong, and what it should be |
| 401 | That the key is missing or isn't one |
| 403 | That this member can't call it |
| 404 | What there is to call |
| 405 | To use `POST` |
| 415 | To send JSON or a form |
| 422 | The sentence of a `require`, or that the app has a mistake. Trying it again doesn't help. |

What goes wrong has `{"ok":false,"error":"…","code":"…"}`, or only the sentence as plain text. A 422 also has `"attempt":3`. With that number, `frag report SESSION.sqlite 3` says [what happened](desktop.md#from-a-session). Postgres and Workers have no numbers. A request has the same room as one from the page.

### A key for a device

Each device gets a member of its own, next to [the people](hosting.md#keys-and-links). `me()` is its name.

```sh
frag keys --out members.json Ana --device Keypad --links http://192.168.1.20:7420
frag --app door.shr serve --members members.json --lan --port 7420
```

`members.links.txt` has the line that it sends along, as in `Authorization: Bearer …`. For a list that is there already, write `--add --device Keypad`.

A device can call what has `pub(http)`, and nothing else. It gets no page and no rows. People and agents can call the same with their keys, and an observer can call the functions. An agent that calls a `pub(http) spark` acts at once, within the rules of that action. What an agent may only propose is a [`draft`](syntax.md#actions) or a `pub(agent)` action on the page, and waits for a person.

The history says which member it was. A device is somebody else than the person at the page, so **Undo** never takes back a reading of a sensor. It also ends there: after a call of a device, a person can't take back what they did before that. So let a device store something only when there is something to store, and ask with a function in between.

In a [packaged app](desktop.md), `/call/` takes the key that `--no-window` prints. A [Worker](hosting.md#cloudflare-worker-with-a-sqlite-backed-durable-object) has no `/call/`. There, and on every host, [`{"op":"call"}`](sessions.md#call-an-action-by-its-name) does the same.

### Whose row it is

A page can keep a button for one person, as in `for visit in visits where visit.by == me():`. That is no rule for a call. Whoever has a key can send `{"id":1}`, whatever their page shows. So put the rule in the action too.

```
pub(web, http) spark remove(id: Int):
    needs visits.write
    require visits.get(id).by == me() else "This isn't yours."
    visits.delete(id)
```

`frag check` tries this. It takes what is on the page of the people in your rows and drills, and calls it as somebody whose page doesn't have it. If that changes a row that was there, it says so. An app where anybody may do that needs a drill that shows it, with `me "Somebody else"` and then `call remove(1)`.

## Test it

A drill calls it by its name, with every value in the order of the parameters, or with names.

| Step | What it does |
| --- | --- |
| `call start("acme", none, "fix the door")` | Somebody calls this action. |
| `call check("4711") expect gives true` | It gives this back. |
| `call stop(none) expect blocked "Nothing is running."` | A `require` stops it, with this whole sentence. |
| `expect says "Started"` | The last one said this. |
| `expect day(none) == [Total { project: "acme", minutes: 90 }]` | A function gives this. It doesn't need a `pub` for it. |

`today` and `now` set the clock, as for [any other step](syntax.md#drills). The three programs above show the rest.
