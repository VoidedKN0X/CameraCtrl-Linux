# CameraCtrl for Linux phones: development

Building, testing and the test hooks. What the app does and how to install it: [README.md](README.md).

Test hooks (every `*_TEST*` variable, screen hooks, test-only options, frame measurements,
`CTRL_BLUR*`) exist only in builds with the `testhooks` cargo feature, which is off by default and
never used by `scripts/build-phone.sh --release` or `scripts/make-release.sh`:
`scripts/build-phone.sh --profile phonetest --features testhooks`, `cargo test --features testhooks`.

## Build

On a PC, cross-compiled for the phone (nothing is built on the phone):

```sh
scripts/make-sysroot.sh                          # once: the phone's libraries, and libcamera's headers
scripts/build-phone.sh --release                 # cross-build for the phone (C++ bridge to libcamera included)
scripts/make-release.sh                          # the release tarball
PHONE=user@172.16.42.1 scripts/install-phone.sh  # build and install into the phone's ~/.local
cargo test                                       # the unit tests (DNG, EXIF, night merge, bracketing, codes, …)
python3 -I scripts/i18n.py table . <android-res> # the translation tables from the Android app's strings
sh scripts/gresource.sh                          # the resource list after adding an icon
python3 -I scripts/make-icon.py <android-res>/ data/icons/com.vknxworks.CameraCtrl.png night  # the app icon
```

`LIBCAMERA_REPO=<apk repository> scripts/make-sysroot.sh` takes libcamera's headers from another repository
(for a phone image with its own libcamera build). A plain `cargo build` on a computer without libcamera
builds with a stand-in that has no cameras, for quick checks.

For checking on a device (test builds): `cameractrl --probe` lists the cameras and checks each delivers frames (nothing
is shown or saved). `CAMERACTRL_TEST=1` runs with its own app id, keyring items and folders (a temporary
folder, or `CAMERACTRL_TEST_DIR=<dir>`), so it never meets the real CameraCtrl, its settings or your photos;
it records a test tone instead of the microphone. `CAMERACTRL_TEST_SOURCE=videotestsrc` replaces the
cameras with GStreamer test patterns (with a matching RAW stream) and two made-up lenses, without asking
libcamera; `CAMERACTRL_TEST_SOURCE=<picture file>` shows that picture instead of the patterns (screenshots). `CAMERACTRL_PAGE=you|modes|settings|
settings:<0..1>|lockon|lockoff|import:<file>` opens a screen, `CAMERACTRL_ACTIONS="2:shoot,5:mode:video,…"`
runs actions after that many seconds (shoot, mode:<m>, pro, tab:<t>, lens:<n>, manual:<iso>/<µs>,
focus:<v>, wb:<preset>, zoom:<v>, torch:on|off, use, retake, stop, scan:<text>, page:<p>, egg, close, quit),
and `CAMERACTRL_DEBUG=1` prints frame rates, exposure and capture timings.

### Long runs and large text (test builds)

`CAMERACTRL_TEST_SOAK=5` goes back to the first screen and opens the next tab or screen every 5 s, round and
round (`CAMERACTRL_TEST_SOAK_ONLY=a,b` only those steps; `blank` is a plain page to compare with), to watch
memory, threads and file descriptors over 10 minutes. `CAMERACTRL_TEST_FONT=1.25` or `CTRL_FONT_SCALE=1.25`
scales text like the system's text size and prints `TEST overflow` lines for anything wider than the
window. `CTRL_TEST_RELEASE=1` reports whether closed screens are freed (release.rs; `=0` keeps their
handlers).

## Releases

Releases are built by GitHub Actions, not on the PC (`.github/workflows/ci.yml`): bump `version` in
`Cargo.toml`, write the release note as the commit message's body, push to main. The tests run first;
then `scripts/make-release.sh` builds the tarball natively on aarch64 in Alpine edge, and the release is
published with the tarball, its SHA-256 and a build attestation.
