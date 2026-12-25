# Run the error somebody else got

Somebody uses your app on their own computer, and it fails. You usually get a stack trace and a guess. A Shrapnel app sends a report that runs. You repeat the failure on your machine, change the program until it works, and ship it. The next time they open the app, it offers to finish what they were doing.

[Tab](../examples/tab/tab.shr) splits bills between the people at home. It has a mistake. When everyone is away, it divides by zero.

## Package the app

[From an empty folder to an app for somebody else](first-app.md) goes through it once with a small program of your own.

```sh
frag desktop examples/tab/tab.shr --out Tab.app --sentry YOUR_DSN
```

`Tab.app` holds the program, the database and the screen. It needs nothing else installed. Use a name without `.app` for one plain executable, which is what Linux and Windows use. It runs on the kind of computer you built it on. With `--replace`, it writes over an earlier one of this program, and over nothing else. The new one keeps its folder for the data. Leave out the program if there is one in the folder where you are, or an `app.shr`.

Each person's data stays in one file on their computer. It holds every decision they made, also the text in rows that they [deleted](syntax.md#rows) since. On macOS it is `~/Library/Application Support/Tab/app.sqlite`. The folder has the name after `app` in your program, and the command prints it as `data_folder`.

[Look into it](sessions.md#look-into-a-session) at any time, also while the app is open.

```sh
frag state "$HOME/Library/Application Support/Tab"
frag history "$HOME/Library/Application Support/Tab"
```

Two apps with the same name share a folder on one computer, even if different people made them. The second one refuses to open if it can tell that the data isn't its own. Before you give an app to others, choose a folder that nobody else uses, such as `--id com.example.tab`. Later releases [keep it](#ship-it).

A packaged app has one person. A program where the page offers a `draft` can't be packaged, because nobody could approve it.

To try the app without touching your own data, start it from a terminal with a folder of its own. For `Tab.app` that is `Tab.app/Contents/MacOS/Tab`.

```sh
./Tab --data try
./Tab --data try --no-window
```

`frag look try` prints the page of the app with the data in that folder, and `--picture page.png` takes [a picture of it](look.md) without opening a window. It changes nothing.

The second line above prints an address instead of opening a window, such as `http://127.0.0.1:56570/#key=a6ee…`. The computer picks a free port each time. Open it in a browser to see the page as the person gets it. `serve --demo` shows it narrower, with drafts and a history beside it. Or send [requests](sessions.md#reviewer-and-browser-protocol) with the part after `#key=`, as in `Authorization: Bearer a6ee…`. `--version` prints the release and the number of the package, such as `tab@23160976bcde (1785499200000)`. On macOS, Finder shows the version, such as `2 (23160976bcde)`. That is the number of the release, counted from the first one that [`--after`](#ship-it) knows of, and the part after the `@`.

Leave out `--sentry` and nothing is sent anywhere. The failure is still saved in that file.

### Use it in a terminal

An app that has something with `pub(cli)` is also a command, on the same rows. `./tab add 30 pizza` does what the button does, and a window that is open shows it. An app without a page only is a command. [Call an app](calls.md#in-a-terminal) has the words to type and what comes back.

### Package it with its data

Give it a session file and `--with-data` to make one file that holds the app, its rows and everything that happened in it. It starts from there on the other computer, and the two copies go their own way.

```sh
frag --app app.sqlite desktop --with-data --out Copy.app
```

Anyone who gets that file can read all of it. Attempts that were turned away stay behind.

A finished app can do the same without `frag`, also while it is open. That is how somebody takes everything to a new computer, keeps a backup, or hands on what they made. **Save a copy** is at the bottom of the page, next to **History**. It puts the copy in their Downloads folder, says where it is, and on a Mac shows it in Finder.

```sh
./Tab --copy Copy.app
```

The copy is an app of its own, with the rows and the history up to now. On a computer that never had `Tab`, it uses the folder of `Tab`, and your next release goes on with those rows. Where `Tab` already has rows, the copy keeps its own beside them, and neither changes the other. Your next release then opens the rows of `Tab`, not those of the copy. So on a new computer, people open the copy before any other `Tab`.

Frag checks first that the file is whole, that every decision is there, and that they lead to the rows on the page. That takes a second or two. It doesn't make every decision since the first one again, so `frag --app app.sqlite verify-session` can still find an old one that isn't what it was.

A copy is signed for this computer only, also if yours is notarized. Somebody else has to [allow it once](first-app.md#give-it-to-somebody).

`POST /copy` with the app's key does it too, and answers with the path, such as `{"file":"~/Downloads/Tab copy.app","can_show":true}`. If it can be shown, `POST /show` selects that copy in Finder.

### Undo

The bar at the bottom of the page has **Undo** and **Redo**, with the decision that they take back or do again, such as “Undo Delete · Dune”. Each press goes one more step, up to 100 decisions, also after the app was closed. Two [quick presses](screens.md#what-a-press-does) go two steps. The rows are as they were before, and the history keeps every step. You write nothing for it, a program can't hide it, and [what it does](sessions.md#undo-and-redo) is the same in a shared session. Nobody can take back what they did before an update of the app or a [`final`](syntax.md#a-decision-that-stays) decision, so ask with [`confirm`](screens.md) before something that deletes a lot.

### Dates and the clock

`today()` and `now()` are what the clock of the person's computer says, in their time zone. Nobody has to set anything up. [Loans](../examples/loans/loans.shr) and [Hours](../examples/hours/hours.shr) are small apps that use dates.

- **Each decision keeps its moment.** If somebody lends a book on Friday evening, the row says Friday whenever you replay it. A report and an upgrade check use that moment too, so something that only goes wrong on the 31st goes wrong here as well.
- **A page that shows the date goes out of date.** It is made again after midnight, and one that uses `now()` is made again every minute. On a page `now()` has no seconds. What was due today is late then, without anybody pressing anything. If they press a button that the new day has changed, nothing happens except that they see the new page.
- **Nothing runs while the app is closed.** While it is open, a page can [`notify`](syntax.md#tell-somebody) its person. After that it works out what is late when somebody opens it again.
- **A wrong clock gives wrong dates.** The app believes the computer. If somebody sets it back, new rows get the earlier date. History stays in the order in which things happened.

`frag look --now 2026-12-24` prints [the page on another day](look.md). To use your app on one, say which day it is. This works for a packaged app, and for `frag` with `look`, `serve`, `play`, `call`, `state` and `hunt`. Use a folder of its own, so that your real data doesn't get a date from the future.

```sh
frag --app examples/loans/loans.shr desktop --out Loans.app
SHRAPNEL_NOW=2026-12-24 ./Loans.app/Contents/MacOS/Loans --data try
SHRAPNEL_NOW=2026-12-24T17:30 frag --app examples/loans/loans.shr serve --demo
```

A day without a time means 9:00. The clock stands still at that moment until you start it again with another one. In a drill, write [`today 2026-12-24`](syntax.md#drills) instead.

These don't follow the clock on the wall:

| What | What it does with a date |
| --- | --- |
| A [drill](syntax.md#drills) without `today` | Runs at 9:00 on 1 January 2026 |
| `frag play`, and a page from `frag pack` | Takes the moment when the run begins, and keeps it. Whoever opens a saved run or a shared link sees that day. |
| A [checkpoint](recovery.md) and a [fuse](workflows.md) | Keep the moment when the fuse began, however long the answer takes |
| A static page from `frag page` or `frag site` | Refuses an app that asks for the date. The page is made once, and would show that day forever. |
| `frag playback` | Refuses it too, because a recording says nothing about when it was made |

## Get the report

Priya marked herself as away and tried to split the rent. The app said it was a mistake in the app, kept her data as it was, and sent one event to Sentry. An event that can't be sent goes out later, or the next time the app is open.

The event has the failing line, the values it had and the steps before it. Its release is the one that `desktop` printed, and its `dist` is the `build` next to it. Two packages of the same program have the same release, also when `--fill` gives old rows something else in each. The build tells them apart, and every package has a higher one than the one before it. Attached is `shrapnel-report.json`. Download it and run it.

```sh
frag reproduce shrapnel-report.json
```

```text
Tab · Division by zero
  in fn share, line 7
    return dollars / people
    with dollars 900, people 0
  from spark split, line 30
    bills.update(bill, each: share(b.dollars, home))
  They chose split(bill 2)
  After join(name "text 2")
        add(dollars 30, what "text 3")
        add(dollars 900, what "text 1")
        leave(person 1)
  bills has dollars 900, each 0, id 2, what "text 1"
  people has home false, id 1, name "text 2"
  It fails the same way here.

This drill fails for as long as this does. Paste it into the app

  drill "split(2) goes through":
      given bills(id: 2, what: "text 1", dollars: 900, each: 0)
      human split(2)
      expect clear

No program was tried. Use --app to try one.
```

That is the program she had, on the rows the failing step read. It isn't a simulation. An action in Shrapnel can only see its rows and what somebody entered, so the same rows and the same entry always fail the same way.

The [drill](syntax.md#drills) at the end does the same with as few rows as it takes. Paste it into the app, and `frag test` fails until the mistake is gone. Then it stays as the test for it, without the report. With [a fix to try](#try-a-fix) it ends with what that does, such as `expect blocked "Nobody is home."`. Add what else should come of it, such as `expect "Split so far" == 900` in this one. You get one if you give a single report. If there is none, the output says why, for example because it takes more than 40 rows to fail like this.

### From a session

An app that you serve yourself needs no Sentry. Each thing that didn't work has a number. The page says it, as in “(Division by zero, attempt 3)”, the answer to a [call](calls.md#with-a-request) has it as `attempt`, and `frag serve` prints it with the command to look at it.

```sh
frag report tab.sqlite
frag report tab.sqlite 3 --out shrapnel-report.json
```

The first one lists all of them, also what a rule refused. The same person who tries the same thing again adds nothing.

## What is in a report

- **Her text is replaced.** `Priya` is sent as `text 2`. The same text gets the same replacement everywhere, so comparisons still hold. Two texts that only differ in capitals or spaces are marked as such. Text that your program or its seed file contains stays, because the program may compare with it.
- **A file keeps its lines and cells,** and so does a list with columns that somebody pasted. Then a mistake in reading it also happens in the report. Days and amounts in it stay, unless they could be something else, such as an account written as `20260731` or `12345678.00`. Any other number, such as a phone number, gets other digits, and every other cell gets a replacement.
- **Numbers, dates, times and yes/no values are sent as they are.** They are usually what went wrong. So is the moment when it happened. Don't send reports from an app where a number or a date is private, such as a birthday.
- **Nobody is named.** In an app that uses [`me()`](syntax.md#who-does-it), whoever was there is `person 1`, also in the rows that say so. The others are `person 2` and so on.
- **A value that was none stays none.** A choice from an `enum` keeps its name, because the program lists it.
- **Rows the action didn't need are left out.** Those it read are kept, up to 200 in each table, so a fix that only looks right fails here too. So are those of a table it hadn't come to yet, because a fix goes on to it. If it failed because it had too much to do, all of them are kept.
- **The report contains your program and its seed file.** Anyone who can open the event in Sentry can read both.
- **The last 10 steps before it are included,** with text replaced the same way. They often show how the rows got that way. Of a long text in one of them, only the beginning is included.
- **Keys and the rest of her history are never in it.**

Some mistakes only happen with the exact text. Then the event says so and names the fields, or `me()` if it takes somebody's name, and the attached report doesn't run. Ask for it, or use `frag report SESSION.sqlite NUMBER --with-text` on a file you may read.

Tell people that your app sends reports.

## Try a fix

Give `reproduce` the changed program.

```sh
frag --app examples/tab/v2/tab.shr reproduce shrapnel-report.json
```

```text
With examples/tab/v2/tab.shr it works.
  The page was only tried without 1 of bills.
  bills #2 each goes to 900

This drill fails without the fix and passes with it. Paste it into the app

  drill "split(2) goes through":
      given bills(id: 2, what: "text 1", dollars: 900, each: 0)
      human split(2)
      expect clear
```

The report left out the bill that the failing step didn't read, and the page shows it. If the fix changes many rows, you see five of each table and how many more there are. `--json` has all of them.

It passes only if the action works now. Look at the values too, because a wrong fix can also work. Otherwise it exits with status 1. You can keep reports in your repository and run all of them on every change.

```sh
frag --app app.shr reproduce reports/*.json
```

Three outcomes no longer fail, and still leave the person without what they tried to do. A rule can stop the action, the page can stop offering it, or it can go through and change nothing. Only you know whether that is right. If it is, accept it for that one report.

```sh
frag --app app.shr reproduce reports/*.json --accept reports/nobody-home.json=refused
```

The other two are `withdrawn` and `nothing`. A report of something that a rule stopped still fails while the same rule stops it. If the action takes other inputs now, the report can't tell you, and it doesn't count as fixed. Try that one by hand with `--out`, below.

Did the tables change since her release? Add the same `--after`, `--fill` and `--drop` as for [the release](#ship-it).

A report has less than her computer does, so a fix can turn out differently there. The output says when that is possible:

- The fix, or the page after it, looks at rows that the report left out. It says how many are missing.
- The fix compares what she wrote with other text, such as `kind == "Iron"`. The report has a stand-in for hers, so it never matches.
- The action goes by the number, the date, the cells, the length or the order of what she wrote, as in `number(kind)`, `read_date(kind)`, `read_csv(kind)` of a single line, `len(kind)` or `by kind`, and didn't before the fix. The stand-in has others.

To see it yourself, open the app one step before it failed.

```sh
frag --app examples/tab/v2/tab.shr reproduce shrapnel-report.json --out try.sqlite
frag --app try.sqlite serve --demo
```

If the app asks for the date, `reproduce` prints the second command with `SHRAPNEL_NOW` in front of it. Use that one. Something that fails on the 31st may work today. If they chose a file, its text from the report is next to the session, such as `try.content.csv`. Choose that one on the page.

## Give it to an agent

```text
Download shrapnel-report.json from this Sentry event.
Run `frag reproduce shrapnel-report.json` to see what failed.
Fix app.shr so the person gets what they were trying to do. Paste the drill that it prints into app.shr.
Then run `frag --app app.shr hunt`. If the same mistake happens some other way, fix that too.
Stop when `frag --app app.shr reproduce shrapnel-report.json`, that hunt and `frag test` all pass.
If it asks for --fill, add --after with our last release, and ask me what old rows should get.
Never add --accept yourself. If only that would make it pass, or the fix changes the inputs, stop and ask me.
Show me the change. Leave the release to me.
```

The agent needs no access to the person's computer, and it can't call the work done while the report still fails.

A report comes from somebody else's computer, so treat it like any other input you don't control. It can only run in Shrapnel, with no files and no network. It can still take a few hundred megabytes of memory and some seconds, so set a limit where reports run by themselves.

## Ship it

Package the new program, and name the release before it. People replace the app and keep their data.

```sh
mkdir -p releases && mv Tab.app releases/Tab-1.app
frag --app app.shr desktop --after releases/Tab-1.app --out Tab.app --sentry YOUR_DSN
```

When they open it, their current rows move to the new program and their history gets an `upgraded` step, “The app was updated to version 2”. Without `--after` it has no number. A package where only comments or layout changed is no update, so it adds no step and **Undo** goes on. What failed before is offered again, in one line at the bottom: “Split Rent” didn’t work earlier because of a mistake in the app. Now it does. Behind **Show** is what they entered, with **Do it now** and **Don’t offer this again**. If the app uses the date, it says when that was. If there were several files, it shows a line of each. Nothing runs by itself, and earlier decisions aren't redone. The offer goes away when they do the same thing themselves with the same entries. If they entered something else since, such as “Rent May” for “Rent”, it shows what that was and asks. For a file, it says how many lines are the same. It also goes away when the button would now do something else.

Only what still matters to them is offered. A mistake in the app counts for 50 of their own decisions, and for 30 days if the app uses the date. Something that a rule turned away has to be the last thing they tried before the update.

### When the tables change

Say what the rows that people already have should get, as in [an upgrade](upgrades.md#change-the-tables). `desktop` compares the tables with the release before, and stops if something has no answer. A column that becomes another type needs both `--drop` and `--fill`, and then every row gets the same value. No fill turns 21 into `Rate.High` and 9 into `Rate.Low`, so keep the old column if its values matter.

```sh
frag --app app.shr desktop --after releases/Tab-1.app --out Tab.app --sentry YOUR_DSN --fill people.floor=1
```

A fill is one value for every row, or a copy of a column with `@column`. Write a date as `--fill bills.due=2026-01-31`. A new column with a [default](syntax.md#a-default-for-a-column) starts with that by itself, and one that can be none starts as none. If the same table loses a column of the same type, the new one could be the old one under a new name, so `desktop` asks. `--fill people.level=@floor` keeps the old values, and `--fill people.level=0` starts without them. If a column could be none and no longer can, the fill only goes to the rows where it was none. The others keep what they had. The value that an error suggests is only a blank one. It can be wrong for your data.

Read `left_behind` in the output before you give the app to anyone. It names each column and table that the new program doesn't have, and says where the values go. `"people.floor": "Copied to people.level."` is a new name. `"Not copied. …"` means that nobody sees what they entered there anymore.

People skip releases. Each package knows what the ones before it needed, so you only answer for the latest change. Somebody who goes from the first release straight to the fifth keeps the same values as somebody who opened all of them. A table they never had starts with the rows of the release they open. Keep the last package you gave out, because the next one needs it.

Try it on your own data first. This writes nothing, and shows which numbers on the page would change.

```sh
frag --app app.shr upgrade "$HOME/Library/Application Support/Tab/app.sqlite" --after releases/Tab-1.app --fill people.floor=1
```

Some problems only show on rows from an earlier release, and a drill never has those. So keep a data folder for each release that people may still have. `--try` opens the new page on a copy of those rows, and makes no app if somebody would stay behind. Write it again for each folder.

```sh
frag --app app.shr desktop --after releases/Tab-1.app --try releases/data-1 --out Tab.app
```

To look further from there, open the new app once with `--data` and a copy of that folder. Then `frag --app COPY hunt` [presses the buttons](hunt.md) on those rows.

A value may still not fit on somebody's computer, or the new page can't open. Then that person stays on the version they had, with their data untouched. The page tells them so, and you get an event with the reason and the version they still have.

An old copy of the app opens newer data with the newer program. It never takes anybody back. If that program needs a newer Frag than the old copy was made with, it asks to open the newer one, and changes nothing.

## Without a desktop app

Any [shared session](sessions.md) can send the same reports.

```sh
frag --app app.shr serve --demo --sentry YOUR_DSN
```

That is for your own computer. [Give each person a link](hosting.md) instead of `--demo` when others use it.

You can also take one from a session file.

```sh
frag report live.sqlite
frag report live.sqlite 1 --out report.json
```

The first command lists what people tried and couldn't do. `fault` marks a mistake in the app. The others ran into one of your rules, or approved a draft that was out of date. You can make a report from a rule, too.

## Limits

- There are no pictures and no charts, and it can only [`notify`](syntax.md#tell-somebody) somebody while it is open. The page can't remember a choice unless a row keeps it, but it can have [a tab for each month](syntax.md#a-tab-for-each-month). Read [what it doesn't have](syntax.md#what-it-doesnt-have) before you choose it for an app.
- An action or a page stops after 1,000,000 small steps. That is enough to go through 100,000 rows once. Rows are found quickly by what a column is equal to, as in `checks.count(habit: h.id)` or `for c in checks where c.habit == h.id:`. From the third time on, that only takes steps for the rows that fit, so a page can do it hundreds of times. If there is more than one of these, it uses the one that the fewest rows have. A condition like `c.day >= start` looks at every row each time. A total of a column, `count`, `sum`, `min` or `max`, takes one step for each row it looks at. A `for` with the same conditions takes four to nine, so `payments.sum(cents, month: m)` costs far less than a loop that adds them up. The part that is the same for every row, such as a function without the row in it, is only worked out once. If a page has to do that often, keep a running total in a row instead.
- The seed file is what each new person starts with. Leave example rows out of it, or they have to delete them. To show somebody a full app, use `frag serve --seed rows.json`.
- Cmd+P prints the whole page, and a [`print`](syntax.md#on-paper-and-on-the-clipboard) has a button for its own part.
- A form can take [the text of a file](syntax.md#the-text-of-a-file). People choose it, or drop it on the page.
- A [`save`](syntax.md#a-file-for-a-spreadsheet) writes its file in Downloads. If there is one with that name, it becomes `loans 2.csv`.
- A [`link`](syntax.md#links-out-of-the-app) opens in the person's own browser or mail program. Nothing from the web opens in the window of the app.
- Closing the window, or Cmd+Q, first asks about text in a form that isn't saved, and about a copy that is still being made. Quitting from the Dock, logging out and shutting down don't ask, and that text is gone.
- The window is tested on macOS. Linux opens the app in the default browser. Windows is untested. Build one package on each kind of computer.
- A macOS app is signed for your own computer only. To give it to others, [sign and notarize it](first-app.md#give-it-to-somebody) with your own Apple identity.
- There is no automatic download of updates. People replace the app themselves.
- A page takes more steps with every row. `frag check` says how many it takes with the seed. Above a tenth of the limit it warns, and lists the parts that take the most: each tab, component, table, loop or condition at the top of the page, and the line inside of it that most of its steps go to. `frag check app.shr --seed ROWS` does that with other rows, which can be a year of made-up ones in a JSON file, a session or the app's data folder, also from the version before if all that is new is tables, and columns with a default or a `?`. The drills keep the app's own seed. `frag state` says the same about the version that a session runs.
- An action takes more steps with a longer text or a longer list. `frag check` and `frag test` say which action of the drills takes the most, and warn above a tenth of the limit. So let a drill give it as much as a person would, for instance with [a loop](syntax.md#a-loop-in-a-drill) or `repeat("2026-12-01;12.50\n", 2500)`. If one goes over the limit in a drill, or with `frag call`, the message says which line takes most of its steps. `split`, `sorted`, `tally` and `join` take a step or less for each item, and a loop over the same list takes several.
- Only SQLite sessions keep failed attempts. Postgres and Workers don't.
- A session opened with `--out` starts every row at its first [revision](screens.md). `reproduce` itself uses the real ones.
- A program that nests calls more than 48 deep can't be reproduced from a report.
- A report covers one action or a page that couldn't open. [Workflows](workflows.md) have [checkpoints](recovery.md) instead.
- The event was tested against a local stand-in for Sentry. `--sentry` takes any DSN that starts with `https://`.
