# Tests of the window

They start the real program and drive it through WebDriver, as a person would: open a character, look at variants, bake sprites, accept, export, drop models, mark a part. Each test ends by checking that the window has collected no error (`window.__errors`) and shown no complaint.

## Run on Linux

Once:

```sh
sudo apt-get install libwebkit2gtk-4.1-dev webkitgtk-webdriver xvfb   # webkit2gtk-driver before Ubuntu 26.04
```

Then, from the root of the repository:

```sh
cargo build --release -p animwright-app -p animwright-cli
cd crates/app/ui-tests
xvfb-run -a -s "-screen 0 1600x1000x24" npm test
```

Node 20 or later is needed, and nothing is installed from npm. The suite takes about a minute and a half on 4 cores.

- The page is built into the program. After a change in `crates/app/ui`, build again, or the old page is tested.
- One file: `xvfb-run -a -s "-screen 0 1600x1000x24" node --test 2-clips.test.mjs`. One test: add `--test-name-pattern=variants` before the file.
- `xvfb-run` gives a screen that nobody sees. With `npm test` alone the windows open on your own screen; keep the mouse away from them.
- `APP` and `CLI` name other programs than the ones in `target/release`.
- A failed test leaves a picture of the window in `screenshots/` (or in `UI_TEST_SCREENSHOTS`).

Each test has a home folder, settings and copies of the examples of its own, in a temporary folder that is deleted afterwards. Nothing is written into the repository or your home, and no network is used.

The tests run only on Linux: WebDriver for the system's web view is offered by WebKitGTK and, with another driver, on Windows, but not on macOS. `0-words.test.mjs` needs no window and runs anywhere.
