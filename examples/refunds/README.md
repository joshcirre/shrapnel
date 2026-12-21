# One refund desk, three customers

Three customers run the same small refund app. Contoso and Fabrikam use the standard one. Northwind wants a second person on anything over $25, so it has [its own short file](northwind.shr).

The app has a bug. Nothing stops two people from refunding the same order.

Run this tour from the repository root. It needs Node and a `frag` with the `rollout` command. If yours doesn't have it, run `./frag dist` and put `target/dist` first in your `PATH`. Play a day at each desk first, through the real host.

```sh
node examples/refunds/play.mjs sessions
```

At Fabrikam, Lee and Sam both refund Mina $40. She paid $40 once.

## 1. Find the case

[Version 2](v2/refunds.shr) adds a rule. Ask for a case where the two versions differ.

```sh
frag --app examples/refunds/v2/refunds.shr hunt examples/refunds/refunds.shr
```

It finds a refund of $41 on a $40 order, and writes a drill for it.

## 2. Try it on what already happened

```sh
frag --app examples/refunds/v2/refunds.shr rollout sessions
```

Fabrikam is held because the new rule would have stopped Sam's refund. The other two are held because nobody there has tried to refund too much. Accept those two, then use the code it prints.

```sh
frag --app examples/refunds/v2/refunds.shr rollout sessions --accept-untried
frag --app examples/refunds/v2/refunds.shr rollout sessions --accept-untried --approve CODE
```

Read Fabrikam's report before you move it.

```sh
frag --app examples/refunds/v2/refunds.shr upgrade sessions/fabrikam.sqlite
```

Open a session that moved to see the new step in its history.

```sh
frag --app sessions/northwind.sqlite serve --demo
```

## 3. Keep one customer's rule, or drop it

Northwind moved with its own rule still in place. See which programs it has run.

```sh
frag versions sessions/northwind.sqlite
```

Now see what would happen if Northwind went back to the standard app. Lee's $40 refund, refused by Northwind's rule, would have gone through.

```sh
frag --app examples/refunds/v2/refunds.shr upgrade sessions/northwind.sqlite --leave Northwind
```

Nothing changes until you add the code. Afterwards, `frag revert sessions/northwind.sqlite` puts the rule back.
