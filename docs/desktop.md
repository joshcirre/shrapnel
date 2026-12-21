# Run the error somebody else got

Somebody uses your app on their own computer, and it fails. You usually get a stack trace and a guess. A Shrapnel app sends a report that runs. You repeat the failure on your machine, change the program until it works, and ship it. The next time they open the app, it offers to finish what they were doing.

[Tab](../examples/tab/tab.shr) splits bills between the people at home. It has a mistake. When everyone is away, it divides by zero.

## Package the app

```sh
frag --app examples/tab/tab.shr desktop --out Tab.app --sentry YOUR_DSN
```

`Tab.app` holds the program, the database and the screen. It needs nothing else installed. Use a name without `.app` for one plain executable, which is what Linux and Windows use. It runs on the kind of computer you built it on.

Each person's data stays in one file on their computer. It holds every decision they made. On macOS it is `~/Library/Application Support/Tab/app.sqlite`. The folder has the name after `app` in your program, and the command prints it as `data_folder`.

Two apps with the same name share a folder on one computer, even if different people made them. The second one refuses to open if it can tell that the data isn't its own. Before you give an app to others, choose a folder that nobody else uses, such as `--id com.example.tab`. Later releases [keep it](#ship-it).

A packaged app has one person. A program where the page offers a `draft` can't be packaged, because nobody could approve it.

To try the app without touching your own data, start it from a terminal with a folder of its own. For `Tab.app` that is `Tab.app/Contents/MacOS/Tab`.

```sh
./Tab --data try
./Tab --data try --no-window
```

The second one prints an address instead of opening a window. `--version` prints the release, such as `tab@23160976bcde`. On macOS the last part is also the version in Finder.

Leave out `--sentry` and nothing is sent anywhere. The failure is still saved in that file.

### Package it with its data

Give it a session file and `--with-data` to make one file that holds the app, its rows and everything that happened in it. It starts from there on the other computer, and the two copies go their own way.

```sh
frag --app app.sqlite desktop --with-data --out Copy.app
```

Anyone who gets that file can read all of it. Attempts that were turned away stay behind.

## Get the report

Priya marked herself as away and tried to split the rent. The app said it was a mistake in the app, kept her data as it was, and sent one event to Sentry. An event that can't be sent goes out later, or the next time the app is open.

The event has the failing line, the values it had and the steps before it. Its release is the one that `desktop` printed. Attached is `shrapnel-report.json`. Download it and run it.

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
No program was tried. Use --app to try one.
```

That is the program she had, on the rows the failing step read. It isn't a simulation. An action in Shrapnel can only see its rows and what somebody entered, so the same rows and the same entry always fail the same way.

## What is in a report

- **Her text is replaced.** `Priya` is sent as `text 2`. The same text gets the same replacement everywhere, so comparisons still hold. Two texts that only differ in capitals or spaces are marked as such. Text that your program or its seed file contains stays, because the program may compare with it.
- **Numbers and yes/no values are sent as they are.** They are usually what went wrong. Don't send reports from an app where a number is private.
- **Rows the action didn't need are left out.** Those it read are kept, up to 200 in each table, so a fix that only looks right fails here too. So are those of a table it hadn't come to yet, because a fix goes on to it. If it failed because it had too much to do, all of them are kept.
- **The report contains your program and its seed file.** Anyone who can open the event in Sentry can read both.
- **The last 10 steps before it are included,** with text replaced the same way. They often show how the rows got that way.
- **Keys and the rest of her history are never in it.**

Some mistakes only happen with the exact text. Then the event says so and names the fields, and the attached report doesn't run. Ask for it, or use `frag report SESSION.sqlite NUMBER --with-text` on a file you may read.

Tell people that your app sends reports.

## Try a fix

Give `reproduce` the changed program.

```sh
frag --app examples/tab/v2/tab.shr reproduce shrapnel-report.json
```

```text
With examples/tab/v2/tab.shr it works.
  bills #2 each goes to 900
  The page was only tried without 1 of bills.
```

The report left out the bill that the failing step didn't read, and the page shows it.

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

To see it yourself, open the app one step before it failed.

```sh
frag --app examples/tab/v2/tab.shr reproduce shrapnel-report.json --out try.sqlite
frag --app try.sqlite serve --demo
```

## Give it to an agent

```text
Download shrapnel-report.json from this Sentry event.
Run `frag reproduce shrapnel-report.json` to see what failed.
Fix app.shr so the person gets what they were trying to do. Add a drill for it.
Then run `frag --app app.shr hunt`. If the same mistake happens some other way, fix that too.
Stop when `frag --app app.shr reproduce shrapnel-report.json`, that hunt and `frag test` all pass.
If it asks for --fill, add --after with our last release, and ask me what old rows should get.
Never add --accept yourself. If only that would make it pass, or the fix changes the inputs, stop and ask me.
Show me the change. Leave the release to me.
```

The agent needs no access to the person's computer, and it can't call the work done while the report still fails.

A report comes from somebody else's computer, so treat it like any other input you don't control. It can only run in Shrapnel, with no files and no network. It can still use a lot of memory, so set a limit where reports run by themselves.

## Ship it

Package the new program, and name the release before it. People replace the app and keep their data.

```sh
mkdir -p releases && mv Tab.app releases/Tab-1.app
frag --app app.shr desktop --after releases/Tab-1.app --out Tab.app --sentry YOUR_DSN
```

When they open it, their current rows move to the new program and their history gets an `upgraded` step. What failed before is offered again: “Split Rent didn’t work earlier because of a mistake in the app. That is fixed.” They choose **Do it now** or **Don’t offer this again**. Nothing runs by itself, and earlier decisions aren't redone. The offer goes away when they do the same thing themselves with the same entries. If they entered something else since, such as “Rent May” for “Rent”, it shows what that was and asks. It also goes away when the button would now do something else.

### When the tables change

Say what the rows that people already have should get, as in [an upgrade](upgrades.md#change-the-tables). `desktop` compares the tables with the release before, and stops if something has no answer. A column that becomes another type needs both `--drop` and `--fill`.

```sh
frag --app app.shr desktop --after releases/Tab-1.app --out Tab.app --sentry YOUR_DSN --fill people.floor=1
```

A fill is one value for every row, or a copy of a column with `@column`. The value that an error suggests is only a blank one. It can be wrong for your data.

People skip releases. Each package knows what the ones before it needed, so you only answer for the latest change. Somebody who goes from the first release straight to the fifth keeps the same values as somebody who opened all of them. A table they never had starts with the rows of the release they open. Keep the last package you gave out, because the next one needs it.

Try it on your own data first. This writes nothing, and shows which numbers on the page would change.

```sh
frag --app app.shr upgrade "$HOME/Library/Application Support/Tab/app.sqlite" --after releases/Tab-1.app --fill people.floor=1
```

Some problems only show on real rows. A value may no longer fit, or the new page can't open. Then that person stays on the version they had, with their data untouched. The page tells them so, and you get an event with the reason and the version they still have.

An old copy of the app opens newer data with the newer program. It never takes anybody back.

## Without a desktop app

Any [shared session](sessions.md) can send the same reports.

```sh
frag --app app.shr serve --demo --sentry YOUR_DSN
```

That is for your own computer. [Give each person a key](hosting.md) instead of `--demo` when others use it.

You can also take one from a session file.

```sh
frag report live.sqlite
frag report live.sqlite 1 --out report.json
```

The first command lists what people tried and couldn't do. `fault` marks a mistake in the app. The others ran into one of your rules, or approved a draft that was out of date. You can make a report from a rule, too.

## Limits

- The language is small. There is no way yet to delete a row, add up only some of a table, store a date or a decimal, read the clock, or compare text without its capitals. Check [what it has](syntax.md) before you choose it for an app.
- An action or a page stops after 1,000,000 small steps. That is enough to go through 100,000 rows once. A loop inside a loop gets there much sooner, so keep a running total in a row instead.
- The window is tested on macOS. Linux opens the app in the default browser. Windows is untested. Build one package on each kind of computer.
- A macOS app is signed for your own computer only. To give it to others, sign and notarize it with your own Apple identity.
- There is no automatic download of updates. People replace the app themselves.
- Only SQLite sessions keep failed attempts. Postgres and Workers don't.
- A session opened with `--out` starts every row at its first [revision](screens.md). `reproduce` itself uses the real ones.
- A program that nests calls more than 48 deep can't be reproduced from a report.
- A report covers one action or a page that couldn't open. [Workflows](workflows.md) have [checkpoints](recovery.md) instead.
- The event was tested against a local stand-in for Sentry. `--sentry` takes any DSN that starts with `https://`.
