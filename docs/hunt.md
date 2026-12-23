# Find a mistake before somebody else does

A replay only covers what already happened. `hunt` looks for something that hasn't. It presses the buttons and fills in the forms of an app by itself. With one version it looks for mistakes. With two it looks for a case where they disagree.

## Look at one version

```sh
frag hunt examples/tab/tab.shr
```

```text
Tab · examples/tab/tab.shr
Tried 13896 decisions in 1263 situations, up to 6 in a row.

A mistake in the app: Division by zero
  in fn share, line 7
    return dollars / people
  from spark split, line 30
    bills.update(bill, each: share(b.dollars, home))
  Beginning with the starting rows
  1  Human add(dollars: 1, what: "A note")
  2  Human split(bill: 1)
```

A mistake is something the app ran into by itself, such as a division by zero. A `require` that says no is the app working, so it isn't listed. Neither is a wrong number on a page that opens.

Run it after a fix. The same mistake often happens some other way too, and [a report](desktop.md#try-a-fix) only covers the way one person found.

To begin with the rows that people have now, use `frag hunt live.sqlite`, or name the data folder of a packaged app. The file is only read. Do this in an app with many forms. A run from the seed only gets about three decisions deep there, and some mistakes need a full page. It says how deep it got.

It exits with status 1 if it comes across a mistake in the version that it looks at, which is the one in `--app` if there are two. A comparison stops at the first changed outcome, so it can miss one. Run the new version by itself as well. With one version, the status is also 1 if the page offered nothing to try. `found` in its JSON is true for a mistake, and for a case where two versions differ.

## What it looks for

- **A mistake in the app**, such as a division by zero or a row that isn't there.
- **A broken rule.** Write what has to be true as an [`always`](syntax.md#a-rule-that-always-holds), and it looks for decisions that break it. This is how it finds a wrong number.
- **A fuse that goes wrong.** It starts each [`fuse`](syntax.md#a-drill-for-a-fuse), gives all kinds of answers, says yes and no, and stops it halfway to see whether it comes to the same point again. What it finds is a drill to paste into your app.

`never_reached` in its JSON lists each `require` that no attempt ran into. Those rules may be right, but nothing here tried them.

## Find a case where two versions differ

Name the new version in `--app` and the older one after `hunt`. It makes the same decisions on both until they disagree.

```sh
frag --app v2/refunds.shr hunt refunds.shr
```

```text
Tried 7 decisions in 1 situation, up to 1 in a row.

They differ here, beginning with the starting rows
  1  Human refund(dollars: 41, order: 1)
     old  goes through, Refunded 41, sends Card.refund(dollars: 41, order: 1)
     new  refused: That is more than Mina paid.

This drill passes on the new version and fails on the old one

  drill "refund(1, 41) is refused":
      human refund(1, 41) expect blocked "That is more than Mina paid."
```

If that is what you wanted, paste the drill into your app. If it isn't, you found out before anyone else did.

A button can keep its label and do something else, such as take off $50 instead of $5. `hunt` presses it on both versions, and prints what it was in the old one.

### Start from a real session

```sh
frag --app v2/refunds.shr hunt live.sqlite
```

This begins with the rows the session holds now. The file is only read, so the host can keep running. Use it when an `upgrade` report says that its history never tried the new code. There is no drill to paste for a case like this, because drills start from the app's own rows. If the tables changed since, add the same `--after`, `--fill` and `--drop` as for [the release](desktop.md#when-the-tables-change).

### Check one customer's version

```sh
frag --app v2/refunds.shr hunt northwind.shr
```

This compares what [Northwind](customers.md) runs now with what they would run on the new base. A session brings its customer's file along in the same way. Paste the drill into the customer's file, because the standard app may answer differently.

To see how a customer differs from the standard app, start with their file: `frag --app northwind.shr hunt refunds.shr`.

## How it looks

- It uses the buttons, forms and approvals the app offers to a person or an agent. A step marked `Agent` is something an agent would do. Anyone could follow the path it prints.
- In an app that uses [`me()`](syntax.md#who-does-it), it also goes there as up to three people that the code or the rows name. If they name nobody, it goes as two others, so it finds what takes two people. The path says who, and the drill has a line such as `me "Maya"`.
- It also [calls](calls.md) what is there for a terminal or a device, with values from the code and the rows. The step of a device is marked `Device`. In a drill they start with `call`. A function with a `pub` that gives something else is a difference too.
- Values come from the code and the rows. A changed `100` is tried as 99, 100 and 101. A coupon code is tried as it is spelled in the rows.
- For [the text of a file](syntax.md#the-text-of-a-file) it takes the ones in your drills, and leaves out the last line, half of the file or one cell, or puts empty lines in.
- It goes deep on the actions that changed, then across the whole app, then on drafts that wait for approval. One version has no changes, so it starts with the whole app. Last, it tries many more values everywhere. It finds a limit on the fourth use of a coupon by using the coupon four times.
- On a long page it starts with the rows that the changed code points at, then takes a different sample of the rest at every step.
- If no changed outcome turns up, it supposes that one row holds a different value, such as a ticket with exactly 10 customers. The report says which value it changed. Check that it can happen.
- Time stands still. It is 9:00 on 1 January 2026, or the moment of the last decision in a session. Put `SHRAPNEL_NOW=2026-12-24` in front of the command for another day. It tries dates close to that, and those in the code and the rows. It never lets a day go by, so a path with steps on two days needs [a drill](syntax.md#drills) of your own.
- It removes steps that don't matter. It prints a drill only after running it on both versions. It never writes one that expects a mistake. If your app already has a drill that the old version fails in the same place, it names that one. If it has no drill for you, it says why.

A changed outcome stops the search. If there isn't one, you get the closest thing it saw. That can be a button that is gone, a different number, a rule that stops what used to be a mistake, other text on the page or a different refusal message.

## When it finds nothing

That isn't proof. The report says how much it tried, how many decisions in a row, whether it stopped at a limit and which changed lines it never reached. A guard the search can't reach is often one that the page already makes impossible.

An app that starts empty may not get past its first form, because that needs a text the search can't guess. `tried` is small then, and `longest_path` too. Begin with what a drill did.

```sh
frag look app.shr --after "A job gets late" --keep rows.sqlite
frag hunt rows.sqlite
```

It stops after 30 seconds, 40,000 tries or 6 steps in a row. Raise those with `--seconds 300`, `--tries 400000` or `--steps 10`. Time is usually what runs out on a page with a thousand rows or more.

It doesn't follow workflows that wait for an answer. Two drafts waiting at once is also out of reach. A difference that needs several exact values at the same time can be missed.
