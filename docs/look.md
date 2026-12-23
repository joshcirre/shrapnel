# See the page without a browser

`frag look` prints the page of an app as text, after some steps, and takes a picture of it when you ask. There is no server to start, no address and nothing to clean up. Use it in place of a browser script. These are for the plants from [the first app](first-app.md).

```sh
frag look app.shr
frag look app.shr 'fill Name: Fern' 'press Add a plant' 'now 2026-07-12' 'press Watered: Fern'
frag look app.shr --after "A plant gets thirsty" --picture thirsty.png --width phone
```

With `--now 2026-07-04`, the second one prints this.

```text
Pressed [Add a plant] with Name: Fern
Pressed [Watered: Fern]

Page "Plants", Sunday 2026-07-12 09:00
Thirsty: 0
- Fern
  Water it on Sunday, 19 July
  [Watered: Fern]
Form [Add a plant]
  Name: (empty) · text
  Days between watering: 7 · whole number

Undo: Watered · Fern
```

It shows what a person sees, in the order of the page. What is in brackets can be pressed, by that name. A form has its button first and then its fields, each with what is in it and what it takes. `-` begins a panel or a row, and `!` a notice. Of a tab that isn't open, and of something that is folded, it shows only the name. `(danger)` and `(warning)` are the tones that ask for attention, and `(primary)` is the button that stands out. The text comes from the program and not from a browser, so it is the same on every computer.

## What it looks at

- **A program**, with the rows of its own seed file, or with others from `--seed ROWS`. That is a seed, a session or a data folder.
- **A saved session** `.sqlite`, or **the data folder** of a packaged app, also while the app is open.

It works on a copy in memory. The file stays as it was, whatever the steps do.

- `--after "DRILL"` begins with everything that a drill did, and `--after "DRILL:7"` with its first 7 steps. The start of the name is enough. If the drill fails, you see the page before the step that fails.
- `--now 2026-07-04T09:00` is the moment. Without it, the page is at the end of the drill from `--after`, or else at this moment.
- `--me Maya` is the page of Maya, for an app that asks for [`me()`](syntax.md#who-does-it). Without it, it is the page of whoever the drill was at, or of the person who did something last in a session. Otherwise it is the page of `You`, and the last line names somebody to look as.
- `--as agent` shows what an agent gets. Its decisions are drafts. In a session that was kept with a draft in it, `press Approve` approves it.
- `--keep after.sqlite` saves the session that the steps made. `frag look after.sqlite`, `frag state --app after.sqlite` and `frag serve --app after.sqlite --demo` go on with it. As `app.sqlite` in a folder, it is what a [packaged app](desktop.md) opens with `--data`.

## Steps

Each step is one argument in quotes. They are done in order.

| Step | What it does |
| --- | --- |
| `open All tools` | Opens a tab, or something that is folded |
| `fill Which tool: Drill` | Fills in a field, as a person would |
| `press Lend it` | Presses a button, or sends a form with what is filled in |
| `press Delete: Drill` | The one with this detail, or in the row that says this |
| `find drill` | Types in the search. `find` alone shows everything again |
| `undo`, `redo` | The last decision |
| `me Maya` | From here on it is Maya who looks and does things. She begins with a page that nothing is filled in on, and can approve what somebody else sent |
| `now 2026-07-04T14:05` | Goes to another moment |
| `look` | Prints the page here too. At the end it always does |
| `picture lent.png` | Takes a picture here |

- **Names** are the words on the page. Capitals don't matter, and the start is enough if only one thing starts that way. A step on something in another tab opens that tab.
- **If several things fit**, it stops and lists them, each as the step to write. `Table 4 > Soup` is the soup in the part of the page that says "Table 4", and `fill Save: Tea > Price: 3` a field in the form with the button Save and the detail Tea.
- **A field** takes `12.50` for money, `2026-07-31` for a date, `yes` or `no`, and the words of a choice in a list. `#3` picks the row with that number. `fill The list: @list.csv` fills in the text of a file, and `@@` begins a text with an `@`. A text can have line breaks in it. A field that you leave alone keeps what the page put in it, and `fill Note:` empties one.
- **A question** before a button gets a yes, and the text has the question.
- **`copy` and `save`** print what they would copy or save.

The same steps give the same numbers from `random`. To see others, press more often, or go on with a session that `--keep` made.

If the app refuses something, or a field is missing, it prints what the person would read, and goes on with the next step. A step that can't be done, such as a button that isn't there, stops with exit code 1. It prints the page there and the names that are closest.

Of a table or a list with more than 20 rows it shows 20, and says how many there are. `--all` shows them all. `--json` prints the same as data, with each step under `steps`.

## Pictures

`--picture page.png` takes a picture of the page at the end, and the step `picture page.png` where it stands. It is the real page, with the open tabs, the search and what is filled in as the steps left them. Look at one before you say that a page is done. The text doesn't show what is too wide or looks wrong.

- It is as wide as the window of a packaged app, 820. `--width phone` is 390, and `--width 1200` is that.
- A very long page is cut at 2400 pixels, so that you can still read it. The text then says how long the page is. Open another tab, or use `find`, to see the rest.
- `--print` shows what a `print` part puts on paper. `press` the one that you mean first, if there are more.

It needs Chrome, Chromium, Edge or Brave on this computer, or what Playwright installed. It opens no window and doesn't touch your own profile. If yours is somewhere else, name the program in `SHRAPNEL_BROWSER`. Without a browser the text still comes, with a line that says how to get the picture and exit code 1.

## What it doesn't show

It has no keyboard and no mouse, so it can't tell you where the cursor goes. It doesn't show the history of a session, for which there is [`frag history`](desktop.md). [Drills](syntax.md) stay the tests. Use `frag look` to find out what to put in them, and to see what a person gets.
