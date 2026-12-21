# From an empty folder to an app for somebody else

You need [Frag](alpha.md#install-frag) and an editor. This makes an app that remembers when plants need water, gives it to somebody, and then gives them a better one. Make a folder and save this in it as `app.shr`.

```shrapnel
app Plants

table plants { id: Int, name: Text, every: Int, due: Date }

pub(web) spark add(name: Text, every: Int):
    needs plants.write
    require every > 0 else "Enter at least 1 day."
    plants.insert(name: trim(name), every: every, due: today() + every)

pub(web) spark water(id: Int):
    needs plants.write
    let plant = plants.get(id)
    plants.update(id, due: today() + plant.every)

drill "A plant gets thirsty":
    human add("Fern", 7)
    expect "Thirsty" == 0
    today 2026-01-08
    expect "Thirsty" == 1

page "Plants":
    needs plants.read
    metric "Thirsty" plants.count(due <= today())
    for plant in plants by due, name:
        panel:
            heading plant.name
            text "Water it on {format(plant.due, "dddd, D MMMM")}"
            button "Watered" detail plant.name -> water(plant.id)
    form "Add a plant" -> add:
        field name "Name"
        field every "Days between watering" default 7
```

`frag test` runs the drill, which is a test that begins on 1 January 2026. `frag serve --demo` prints an address to open in a browser. What you add there is in `.shrapnel/Plants.demo.sqlite`. Delete that file when you changed the program and want to start over, or follow the message that you get.

## Make the app

```sh
frag desktop --out Plants.app --id com.example.plants
Plants.app/Contents/MacOS/Plants --data try
```

The first line makes one app with everything in it, for the kind of computer that you are on. On Linux, leave out `.app` and start `./Plants`. `--id` names the folder for the data, so choose something that nobody else uses. The second line opens the app with its data in the folder `try`. Add a fern.

## Give it to somebody

A Mac doesn't trust an app from another computer. With an Apple developer account you sign it, and Apple checks it.

```sh
codesign --force --options runtime --timestamp --sign "Developer ID Application: YOUR NAME (TEAM)" Plants.app
ditto -c -k --keepParent Plants.app Plants.zip
xcrun notarytool submit Plants.zip --keychain-profile YOUR_PROFILE --wait
xcrun stapler staple Plants.app && ditto -c -k --keepParent Plants.app Plants.zip
```

Without one, send the zip from the second line. They open the app once, get a warning, and then choose **Open Anyway** in System Settings, under Privacy & Security.

## Make it better

Now you want to see how often each plant got water. Keep the app that you gave away, because the next one has to fit its data. Change the first three of these lines in `app.shr`, and add the last one under the `text`.

```text
table plants { id: Int, name: Text, every: Int, due: Date, times: Int }
    plants.insert(name: trim(name), every: every, due: today() + every, times: 0)
    plants.update(id, due: today() + plant.every, times: plant.times + 1)
            caption "Watered so far: {plant.times}"
```

```sh
mkdir releases && mv Plants.app releases/Plants-1.app
frag upgrade try --after releases/Plants-1.app --fill plants.times=0
frag desktop --after releases/Plants-1.app --fill plants.times=0 --out Plants.app
```

Run `frag test` before that. `--fill` says what the plants they already have get in the new column. `upgrade` shows what would change on your own rows, and changes nothing. Open the new app with `--data try`, and the fern is still there. The other person replaces their app with yours and keeps their plants too. Next, let the app [send you what went wrong](desktop.md), try it [on another day](desktop.md#dates-and-the-clock), or read [the whole language](syntax.md).
