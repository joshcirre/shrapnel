# The Shrapnel site

[Home](https://shrapnel-lang.pages.dev/) and [the checkout example](https://shrapnel-lang.pages.dev/example/) are Shrapnel screens. The public site contains static HTML, examples, a stylesheet, Geist and SVGs. Visiting it requires no JavaScript, cookies, inference or access to this repository.

## Build

From the repository root with Rust and OpenSSL installed, run the following commands.

```sh
./shr test website
./website/build.sh
```

The script stages an explicit list of files under `target/landing/`. A failed compilation leaves the last successful build in place. Supply `SHR_BIN` to use a built executable. To redraw the illustration after changing the geometry, run `node website/art.mjs`. The SVG is checked in, so normal builds do not require Node.

The [home screen](home.shr) contains the copy and layout. The [example](example.shr) and [fictional order](example.seed.json) define the two outcomes. The source links intentionally publish these two tiny programs as text. Never put real transactions, tokens or private inputs in this directory.

## Compile your own page

```sh
./shr --app website/example.shr page --out target/example.html
```

Use `page` for a static screen or a small decision tree. The compiler checks scenarios and example assertions, evaluates each reachable web button path from the seed, and renders one HTML document. Fragment links select a branch. **Rewind one step** returns to its parent. The browser can bookmark a result, navigate forward and back, or open a direct link with scripts disabled.

Every branch is public, even when hidden by CSS. The compiler outputs the web projection, including any data it displays. It does not bundle the program, raw seed, action arguments, agent-only evidence or database. Use only trusted programs with public content. Changing a page requires rebuilding it.

```text
screen "About" {
  nav { link "Home" to "/" }
  title "A decision you can revisit"
  image "/assets/diagram.svg" alt "Two paths from one checkpoint"
  footer { link "Example" to "/example/" tone accent }
}
```

- The optional `--stylesheet` and `--icon` flags take root-relative paths. `--description` sets the HTML summary. Copy linked assets to the corresponding public paths yourself.
- Use a quoted site path for `link` and `image`. Only ASCII letters, digits, dots, underscores, slashes and hyphens are accepted. External origins, dot segments and computed paths are rejected. Use `alt ""` for a purely decorative image. The offline player shows labels without fetching assets.
- The compiler limits each page to 64 checkpoints and 4 MiB of HTML. Forms, bars and open-ended play need [the portable player](../docs/screens.md). The static renderer never opens a workflow journal or executes a remote operation.

## Check and publish

Install the dependencies in `tests/browser` as described in the [verification guide](../README.md#verify). The tests check the upload list, keyboard navigation, history, deep links, mobile layout, and accessibility in Chromium, Firefox and WebKit.

```sh
npm run test:page --prefix tests/browser
```

Use the existing `shrapnel-lang` project with a Pages-authorized Wrangler login. The root `wrangler.jsonc` belongs to Fire Drill. Deploy only the staged directory, from outside that configuration. These commands publish immediately to production.

```sh
./website/build.sh
output="$PWD/target/landing"
scratch=$(mktemp -d)
(
  cd "$scratch" &&
  npx --yes wrangler@4.173.1 pages deploy "$output" --project-name shrapnel-lang --branch main
)
rmdir "$scratch"
LANDING_URL=https://shrapnel-lang.pages.dev npm run test:page --prefix tests/browser
```

The remote test compares every hosted file with the rebuild and checks the content policy and missing-page status. A direct upload is independent of Git pushes. See [Cloudflare Pages Direct Upload](https://developers.cloudflare.com/pages/get-started/direct-upload/).

Geist Latin variable came from `@fontsource-variable/geist@5.3.1` under the [SIL Open Font License](assets/geist-license.txt).
