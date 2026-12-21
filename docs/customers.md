# Give one customer their own version

Most customers run the same app. One of them needs a different rule. Keep one program, and put only the difference in a file with their name.

In the app, mark what a customer may replace with `open`.

```text
open fn needs_second(dollars: Int) -> Bool:
    return dollars > 100
```

Then start their file. It sits beside `refunds.shr`.

```sh
frag --app refunds.shr customize Northwind
```

The new file lists every function and drill they may replace, as comments. Uncomment what is different for them, change it, and delete the rest.

```text
tenant Northwind of refunds

// Northwind wants a second person on anything over $25.
fn needs_second(dollars: Int) -> Bool:
    return dollars > 25

drill "A small refund goes straight through":
    human refund(3, 20)
    expect "Refunded" == 20
```

The app's own drill of that name refunds $40, which Northwind's rule turns away. The app marks that drill `open`, so they can write their own.

Use the file like any other app.

```sh
frag test northwind.shr
frag --app northwind.shr serve --demo --db northwind.sqlite
```

Keep only what differs. Frag refuses a function that is the same as the base app's, because that copy would miss every later change to it.

## What a customer can change

- **What an `open fn` does.** It keeps the same inputs and result. It can't read more than the base function declares, and it can't send or ask for anything. It can change rows only if the base function does, and only in the tables that one names with `.write`. If the base function never turns a decision away, theirs can't do what might. It can't use `require`, read, update or delete a row by its ID, add a row with an ID of its own choice, divide by something that could be zero, take an item that a list may not have, or make a date that may not exist. It can still fail the way any code can, such as on a number that gets too large. Write a drill for the values you care about.
- **An `open drill`.** Mark a drill `open` when its example depends on a rule the customer may change. Theirs replaces it.
- **Extra drills.** They run with the app's own.
- **The rows they start with.** Put them in `northwind.seed.json`. Without that file they get the app's own rows. Drills always run on the app's rows.

Nothing else. The tables, actions, permissions and page come from the base app, and the compiler checks that the rest of the program is identical. Every drill that isn't `open` still has to pass, so a customer's file can't break a promise you made to everyone.

If only the starting rows differ, skip the file and start the standard app with `serve --seed northwind-rows.json`. Reopen that session by its `.sqlite` file.

An `open fn` that changes rows lets them do something else at one moment, such as keeping a list of who was let in.

```text
open fn let_in(guest: Int, name: Text):
    needs log.write
    log.insert(guest: guest, text: "Welcome, {name}")
```

Their own can add three rows, or none with a single `return`. The rows are in the base app's tables, so think of what the page does with them. An `open fn` with a `say` in it lets them choose those words.

## Update the base app

`rollout` applies each customer's file to the new base, then replays their own history on the result.

```sh
frag --app v2/refunds.shr rollout sessions/
```

The session stores the customer's file, so you don't need a copy of it. Read one customer's full report with `upgrade`. It brings their file along too.

```sh
frag --app v2/refunds.shr upgrade sessions/northwind.sqlite
```

After the move, start the host from the session. It holds the new program with the customer's rules in it.

```sh
frag --app sessions/northwind.sqlite serve --demo
```

A customer is held if the base changed a function they replaced, because the fix doesn't reach them. If their rule is still right, add `--accept northwind`. The same release won't hold them again.

If their file no longer fits, or the new base fails one of their drills, that session can't move. The others continue. To repair it:

1. Print the customer's file from the session with `frag versions sessions/northwind.sqlite --source 1`. Use the number of the current version.
2. Save it beside the new base app and change it until `frag test northwind.shr` passes.
3. Move the session with `frag --app northwind.shr upgrade sessions/northwind.sqlite`.

Use the same third step whenever you change a customer's file.

## Go back to the standard app

```sh
frag --app refunds.shr upgrade northwind.sqlite --leave Northwind
```

You have to name the customer. Without `--leave`, the session keeps their rules. The preview shows what their rule was stopping.

```text
Would turn out differently
  after 1   Lee's refund(dollars: 40, order: 1)
           was refused (A second person must approve this refund. Request it instead.) and would go through
```

Their rows and history stay. Use their file with `upgrade`, or `frag revert`, to put the rule back.

## Limits

- Each customer has their own session file and their own rows. This isn't row-level separation inside one database.
- A program can't see who is acting, so a rule can ask for a second person but not for a manager.
- The customer's name is a label. It isn't a sign-in.
