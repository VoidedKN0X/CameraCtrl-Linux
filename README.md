# CameraCtrl for Linux phones

[![Tests](https://github.com/VoidedKN0X/CameraCtrl-Linux/actions/workflows/ci.yml/badge.svg?branch=main&event=push)](https://github.com/VoidedKN0X/CameraCtrl-Linux/actions/workflows/ci.yml) [![Latest release](https://img.shields.io/github/v/release/VoidedKN0X/CameraCtrl-Linux?label=release)](https://github.com/VoidedKN0X/CameraCtrl-Linux/releases/latest) [![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue)](LICENSE)

**A private, offline camera that saves the sensor's own RAW data, on every lens libcamera lets apps use, for postmarketOS / Phosh.**

The Linux port of [CameraCtrl](https://github.com/VoidedKN0X/CameraCtrl) for Android: the same app,
written natively in Rust with GTK 4 and libadwaita (no emulation, no web view), on libcamera. It shoots
RAW (DNG) on every lens that has a RAW stream, alongside or instead of JPEG. It never goes online and has no
location access, so nothing leaves your phone and no photo ever carries your position.

Part of the Ctrl series by VKNXWorks.

## Screenshots

<p>
  <img src="data/screenshots/1-photo.png" width="200" alt="Photo mode with RAW + JPEG, timer, grid, flash and torch">
  <img src="data/screenshots/2-pro-controls.png" width="200" alt="Pro controls: ISO, shutter, focus, white balance and exposure">
  <img src="data/screenshots/3-settings.png" width="200" alt="Settings">
</p>

## Features

- **RAW from the sensor:** saves DNG files with the sensor's own Bayer data, before any processing, with
  the colour filter layout, black and white levels, the white balance as shot and a colour matrix from the
  camera's tuning. Open them in [LumenCtrl](https://github.com/VoidedKN0X/LumenCtrl) or any RAW editor
- **Every RAW profile, detected on your phone:** RAW16, RAW12 and RAW10 (packed or not) are turned into
  DNG; the RAW profile setting picks one where a lens offers several. Nothing is hard-coded per phone model
- **Maximum resolution mode** where a lens offers a sensor mode beyond its normal full size (the setting and
  the MAX RES chip appear on such lenses; the camera modes page says per lens whether it's there)
- **Every lens:** each camera libcamera reports, in the lens row above the shutter, with digital zoom by
  pinching (up to 8×)
- **Camera modes page** (the info button): everything libcamera reports for each lens: sensor size and pixel
  count, colour filter, RAW formats and sizes, maximum resolution mode, JPEG and video sizes and frame
  rates, ISO and shutter ranges, the focus range, whether close-up switching can use the lens, and the
  camera pipeline
- **Pro controls:** manual ISO and shutter speed (down to the lens's longest exposure), manual focus, white
  balance presets (from the camera's own white-balance tuning) and exposure compensation
- **Tap to focus**, rule-of-thirds grid, self-timer (3 or 10 s), torch
- **Flash for photos:** off, automatic or on, on phones with a flash LED. With automatic exposure the
  camera measures with the light on first; with manual exposure the light comes on for the photo
- **Volume keys as the shutter:** either volume key takes a photo, or starts and stops a video, while the
  viewfinder is open (can be turned off)
- **Exposure bracketing:** 3 photos ±1 or ±2 EV, or 5 photos ±1 EV, in one press (the **BKT** chip), on
  lenses with manual exposure. The shutter speed changes first; ISO takes over past a quarter second
- **Histogram, focus peaking and a level:** a live brightness histogram, orange edges on what's sharp while
  you focus by hand, and a horizon line (from the accelerometer) that turns orange when the phone is straight
- **Zero shutter lag and Ultra HDR photos** settings, used on lenses that offer them
- **Automatic lens switching for close-ups (macro):** when the subject is closer than the lens in use can
  focus, CameraCtrl switches to a lens that focuses closer, and back again when the subject is farther away,
  going only by what the camera reports for each lens (a **MACRO** pill shows while it's switched; tap it to
  go back). The camera modes page says per lens whether it can be used and why not
- **Night mode:** takes a burst of 6 (handheld) or 8 (tripod) photos, lines them up and merges them into
  one JPEG with much less noise. It's a multi-frame merge, not one long exposure, and the app says so; RAW
  stays in Photo mode
- **Interval shooting and timelapses:** a photo every 1 s to 10 min, for a number of shots, a length of time
  or until you stop. Keep every photo, or let CameraCtrl build a timelapse video (30 fps, HEVC or H.264) on
  the phone. The run goes on with the screen dimmed or off and with the window closed (a notification with
  Stop shows meanwhile), and the phone is kept from suspending until it ends
- **QR code and barcode scanner:** reads QR, Data Matrix, Aztec, PDF417 and the common barcodes on the
  phone (with rxing, the Rust port of ZXing). Copy or share what it says; links open only when you tap
  Open, with the full address shown; Wi-Fi codes can be added to the phone's networks (NetworkManager asks
  for permission where it needs to) or their password copied
- **Video** in 4K or 1080p, HEVC or H.264 on the phone's hardware encoder, with sound. **24, 30 or 60
  fps**, **stabilisation** and **10-bit HDR (HLG)**, each where the lens offers it at that resolution; the
  line under the viewfinder shows what is used
- **A photo for other apps and scripts:** `cameractrl --take-photo FILE` opens the viewfinder for one
  photo; you check it (**Use photo** or **Retake**) and it's written to that file only, not saved in your
  library
- **Settings export and import:** save your photo, viewfinder and video settings to a file and use them
  again later, on another phone, or in CameraCtrl for Android (the same file format). The app lock and
  privacy settings are never in it
- **Formats:** RAW + JPEG, RAW only or JPEG only, with JPEG quality 90 to 100 %
- **No location, ever:** CameraCtrl can't read your location at all
- **App lock** with its own PIN (stretched with 600,000 rounds of PBKDF2, the key kept in the keyring) and
  optional fingerprint unlock (fprintd), lock again after a time away, "Forgot PIN?" reset
- **English, Dutch, French and German**, following the phone's language
- **Ctrl Tonal look**, as in CameraCtrl 0.11 for Android: an always-black viewfinder, and pages built from
  deep tones of one colour family (soft light ones in light mode), with settings lists as solid rounded
  blocks one tone above the background, icons in small tiles, accent switches that tick through feedbackd,
  square back buttons and the system fonts only (the phone's monospace font for labels and numbers). Dark
  and light follow Phosh's dark-style setting or your choice (System, Light, Dark, Black). **Colour from
  wallpaper** (on by default) takes the tones from the phone's accent colour, otherwise from CameraCtrl's
  orange; **Reduce transparency** is kept for settings files and the other Ctrl apps (CameraCtrl has no
  see-through panels)
- **A hidden easter egg**: tap the shutter ten times in quick succession (the photos are still taken)
- **App-grid shortcuts:** long-press the icon for Take a photo, Record a video, Scan a code, Night photo and
  Interval shooting (also `cameractrl --photo|--video|--scan|--night|--interval`)

Photos are saved in **Pictures/CameraCtrl**, videos in **Videos/CameraCtrl** (the XDG folders), where
galleries such as [GalleryCtrl](https://github.com/VoidedKN0X/GalleryCtrl-Linux) show them.

## On the Fairphone 6

What its two back cameras offer through libcamera (the camera modes page shows it live):

- **Lens 1 (Sony IMX896):** 4088 × 3072 JPEG, RAW10 DNG at 4096 × 3072, ISO 100–6400, autofocus,
  white-balance presets from the phone's tuning file
- **Lens 2 (OmniVision OV13B10):** 4200 × 3120 JPEG, RAW10 DNG at 4208 × 3120, ISO 100–1550, autofocus;
  it has no tuning file yet, so it uses libcamera's generic one (automatic white balance only)
- Both run through libcamera's software ISP (the "simple" pipeline), which has no noise reduction: photos
  in low light are grainy. Night mode, which averages 6 or 8 frames, is the way around it, and the DNG
  keeps the sensor's data for a RAW editor's denoising. The sensors have no mode beyond their normal full
  size, so maximum resolution mode isn't offered; there's no zero shutter lag, Ultra HDR, stabilisation,
  10-bit video or 60 fps to use, and libcamera doesn't report focal lengths, so the lenses are numbered and
  close-up switching has nothing to compare (the camera modes page says so)
- Video: 4K and 1080p at 30 fps (libcamera's simple pipeline has no working frame-rate control, so 24 and
  60 fps fall back to 30, as the line under the viewfinder shows), HEVC or H.264 on the phone's hardware
  encoder; the flash is the white LED used as a torch. Shutter speeds go up to the frame time, 1/30 s:
  the pipeline doesn't stretch frames for longer exposures, so night mode's tripod setting gets its
  light from more frames and ISO rather than longer ones

## Install

**With apk (recommended).** Add the [Ctrl apk repository](https://github.com/VoidedKN0X/ctrl-apk) to the phone once (three commands, in its README), then:

```sh
sudo apk add camctrl
```

The package is called `camctrl` because Alpine already has a different app called `cameractrl`. It installs in `/usr` with everything it needs, and updates with the rest of the system (`sudo apk upgrade`, or GNOME Software's updates).

**Or by hand, from a release:**

On the phone (postmarketOS / Alpine edge, aarch64), the packages it uses (most come with Phosh):

```sh
sudo apk add gtk4.0 libadwaita libcamera libcamera-ipa gnome-keyring \
  gst-plugins-base gst-plugins-good gst-plugins-bad
```

Then download `CameraCtrl-Linux-<version>-aarch64-alpine.tar.gz` from the releases, and:

```sh
tar -xzf CameraCtrl-Linux-*-aarch64-alpine.tar.gz
cd CameraCtrl-Linux-*-aarch64-alpine
sh install.sh
```

It installs into `~/.local` (no root). Open CameraCtrl from the app grid. Fingerprint unlock needs fprintd
with an enrolled finger; the flash needs write access to the LED's brightness (the `feedbackd` group on
postmarketOS); sound in videos comes from the default microphone (PipeWire/PulseAudio).

## Built by GitHub

**Built by GitHub, not on a personal computer.** Releases are built by [GitHub Actions](.github/workflows/ci.yml)
from the code in this repository, natively on aarch64 in Alpine edge, after the tests pass; the job that
builds has no secrets and the job that publishes runs none of the app's code.

**Check a download.** Compare `sha256sum CameraCtrl-Linux-<version>-aarch64-alpine.tar.gz` with the SHA-256 in
the release notes, and check where it was built with the [GitHub CLI](https://cli.github.com/):
`gh attestation verify CameraCtrl-Linux-<version>-aarch64-alpine.tar.gz -R VoidedKN0X/CameraCtrl-Linux --signer-workflow VoidedKN0X/ctrl-apk/.github/workflows/app-release.yml`
(the release workflow is shared by all Ctrl apps and lives in the Ctrl apk repository).

## Privacy

CameraCtrl has no server of its own and no analytics. It only talks to the servers and services you set up or that the app is for, and sends your data, sign-ins and keys nowhere else.

## Security

Found a security problem? Please don't open a public issue: [report it privately](https://github.com/VoidedKN0X/CameraCtrl-Linux/security/advisories/new). [SECURITY.md](SECURITY.md) says what counts, which versions get fixes and how releases are built and protected.

## What can't exist on Phosh

**The lock-screen camera** (a double press of the power key, the camera over the lock screen): Phosh's lock
screen has no camera launcher and apps can't show over it. **Being the default camera**: GNOME and Phosh
have no "default camera" setting or camera intent (other apps open their own camera stream through the
camera portal), so CameraCtrl offers `cameractrl --take-photo FILE` for scripts and apps that run it, and
app-grid shortcuts. **Android's "take a photo" intent result** (EXTRA_OUTPUT or a small inline picture) maps
to that file. **Hide in screenshots** and **Hide in recent apps**: Wayland compositors give apps no way to
keep their window out of screenshots or the app switcher, so those switches are left out (a settings file
from Android keeps them as they are). **The camera permission and the microphone permission**: Linux has no
per-app permission prompt for native apps; GNOME's privacy switch for the camera is respected. **Android's
foreground service** maps to CameraCtrl keeping running (with a notification and Stop) while an interval run
goes on, and a suspend inhibitor; **lowering the screen brightness** for "Dim screen" isn't possible for an
app, so the screen goes black instead. **Android's "add network" screen** for Wi-Fi codes maps to
NetworkManager, which asks for authorisation itself. **The share sheet**: Phosh has none, so Share opens the
code's text in an app you pick. **Tap to focus on a spot**: libcamera's software ISP focuses on the middle
of the picture, so a tap starts a focus scan there. **The phone's screen lock for "Forgot PIN?"**: there is
no API for apps to ask for it; with a fingerprint set up, it's asked for instead. **Per-app language** is an
Android setting; CameraCtrl follows the phone's language. **The colour from the wallpaper** is the phone's
accent colour (libadwaita's): Phosh has no Material You palette, so every tone is worked out from that one
colour, as CameraCtrl for Android does from its own orange. **The app icon** is the Android one on its dark
tile: a desktop icon can't switch between the light and dark tile with the theme, and Phosh has no themed
(monochrome) icons.

## Development

Building from source and testing: [DEVELOPMENT.md](DEVELOPMENT.md).

## Support the project

CameraCtrl is free and open source. If it's useful to you, you can support development on [GitHub Sponsors](https://github.com/sponsors/VoidedKN0X). Bugs and ideas are welcome in the [issue tracker](https://github.com/VoidedKN0X/CameraCtrl-Linux/issues). Starring the repo helps too.

## The Ctrl series

Native apps for self-hosted services and everyday tools, all with the same design. Most of them exist for Android and for Linux phones (postmarketOS / Phosh). The Android apps install from their Releases page or the [CtrlF-Droid](https://github.com/VoidedKN0X/CtrlF-Droid) F-Droid repo, the Linux apps with apk from the [Ctrl apk repository](https://github.com/VoidedKN0X/ctrl-apk).

| App | What it's for | Android | Linux |
| --- | --- | --- | --- |
| AdCtrl | Control your AdGuard Home DNS server | [AdCtrl](https://github.com/VoidedKN0X/AdCtrl) | [AdCtrl-Linux](https://github.com/VoidedKN0X/AdCtrl-Linux) |
| ArrCtrl | Radarr, Sonarr, Prowlarr, Bazarr, qBittorrent, autobrr and Cleanuparr in one app | [ArrCtrl](https://github.com/VoidedKN0X/ArrCtrl) | [ArrCtrl-Linux](https://github.com/VoidedKN0X/ArrCtrl-Linux) |
| AskCtrl | Chat with Claude, OpenAI and your own AI servers, with your own keys | [AskCtrl](https://github.com/VoidedKN0X/AskCtrl) | [AskCtrl-Linux](https://github.com/VoidedKN0X/AskCtrl-Linux) |
| AuthCtrl | Offline two-factor authenticator with an encrypted vault | [AuthCtrl](https://github.com/VoidedKN0X/AuthCtrl) | [AuthCtrl-Linux](https://github.com/VoidedKN0X/AuthCtrl-Linux) |
| BeamCtrl | TV remote for phones with an IR blaster | [BeamCtrl](https://github.com/VoidedKN0X/BeamCtrl) | – |
| BinCtrl | Waste collection calendar for Belgium, with reminders | [BinCtrl](https://github.com/VoidedKN0X/BinCtrl) | [BinCtrl-Linux](https://github.com/VoidedKN0X/BinCtrl-Linux) |
| CallCtrl | Phone app: dialer, call history and in-call screen | [CallCtrl](https://github.com/VoidedKN0X/CallCtrl) | – |
| **CameraCtrl** (this app) | Private camera with RAW (DNG) on every lens | [CameraCtrl](https://github.com/VoidedKN0X/CameraCtrl) | [CameraCtrl-Linux](https://github.com/VoidedKN0X/CameraCtrl-Linux) |
| ChatCtrl | Matrix chat client for matrix.org and self-hosted Synapse | [ChatCtrl](https://github.com/VoidedKN0X/ChatCtrl) | [ChatCtrl-Linux](https://github.com/VoidedKN0X/ChatCtrl-Linux) |
| ClockCtrl | Alarms, timers, stopwatch and world clock | [ClockCtrl](https://github.com/VoidedKN0X/ClockCtrl) | [ClockCtrl-Linux](https://github.com/VoidedKN0X/ClockCtrl-Linux) |
| ContactCtrl | Contacts: browse, edit, import and export | [ContactCtrl](https://github.com/VoidedKN0X/ContactCtrl) | – |
| CordCtrl | Unofficial, native Discord client | [CordCtrl](https://github.com/VoidedKN0X/CordCtrl) | [CordCtrl-Linux](https://github.com/VoidedKN0X/CordCtrl-Linux) |
| CraftyCtrl | Manage Minecraft servers on Crafty Controller | [CraftyCtrl](https://github.com/VoidedKN0X/CraftyCtrl) | [CraftyCtrl-Linux](https://github.com/VoidedKN0X/CraftyCtrl-Linux) |
| DateCtrl | Calendar for the calendars on your phone and your accounts | [DateCtrl](https://github.com/VoidedKN0X/DateCtrl) | [DateCtrl-Linux](https://github.com/VoidedKN0X/DateCtrl-Linux) |
| DiagCtrl | Offline phone tests and reports | [DiagCtrl](https://github.com/VoidedKN0X/DiagCtrl) | – |
| DocCtrl | Private, offline viewer for PDFs, e-books and comics | [DocCtrl](https://github.com/VoidedKN0X/DocCtrl) | [DocCtrl-Linux](https://github.com/VoidedKN0X/DocCtrl-Linux) |
| FilesCtrl | File manager with NFS, SMB, SFTP, FTP and WebDAV | [FilesCtrl](https://github.com/VoidedKN0X/FilesCtrl) | [FilesCtrl-Linux](https://github.com/VoidedKN0X/FilesCtrl-Linux) |
| FluxCtrl | Native Fluxer chat client with voice and video calls | [FluxCtrl](https://github.com/VoidedKN0X/FluxCtrl) | [FluxCtrl-Linux](https://github.com/VoidedKN0X/FluxCtrl-Linux) |
| FrigateCtrl | Watch and review your Frigate NVR cameras | [FrigateCtrl](https://github.com/VoidedKN0X/FrigateCtrl) | [FrigateCtrl-Linux](https://github.com/VoidedKN0X/FrigateCtrl-Linux) |
| GalleryCtrl | Private, offline gallery with an encrypted vault | [GalleryCtrl](https://github.com/VoidedKN0X/GalleryCtrl) | [GalleryCtrl-Linux](https://github.com/VoidedKN0X/GalleryCtrl-Linux) |
| HomeCtrl | Native app for your Home Assistant | [HomeCtrl](https://github.com/VoidedKN0X/HomeCtrl) | [HomeCtrl-Linux](https://github.com/VoidedKN0X/HomeCtrl-Linux) |
| ImmichCtrl | Photos and backup for your Immich server | [ImmichCtrl](https://github.com/VoidedKN0X/ImmichCtrl) | [ImmichCtrl-Linux](https://github.com/VoidedKN0X/ImmichCtrl-Linux) |
| JellyCtrl | Movies, shows, music and Live TV from Jellyfin | [JellyCtrl](https://github.com/VoidedKN0X/JellyCtrl) | [JellyCtrl-Linux](https://github.com/VoidedKN0X/JellyCtrl-Linux) |
| LijnCtrl | Live De Lijn bus and tram departures | [LijnCtrl](https://github.com/VoidedKN0X/LijnCtrl) | [LijnCtrl-Linux](https://github.com/VoidedKN0X/LijnCtrl-Linux) |
| LinkCtrl | Connect your phone and computer (KDE Connect) | [LinkCtrl](https://github.com/VoidedKN0X/LinkCtrl) | [LinkCtrl-Linux](https://github.com/VoidedKN0X/LinkCtrl-Linux) |
| LumenCtrl | Private, offline photo and video editor | [LumenCtrl](https://github.com/VoidedKN0X/LumenCtrl) | [LumenCtrl-Linux](https://github.com/VoidedKN0X/LumenCtrl-Linux) |
| MailCtrl | Email for Gmail and Proton Mail | [MailCtrl](https://github.com/VoidedKN0X/MailCtrl) | [MailCtrl-Linux](https://github.com/VoidedKN0X/MailCtrl-Linux) |
| MapsCtrl | Private, offline maps and navigation | [MapsCtrl](https://github.com/VoidedKN0X/MapsCtrl) | [MapsCtrl-Linux](https://github.com/VoidedKN0X/MapsCtrl-Linux) |
| MemoCtrl | Notes on your Memos server | [MemoCtrl](https://github.com/VoidedKN0X/MemoCtrl) | [MemoCtrl-Linux](https://github.com/VoidedKN0X/MemoCtrl-Linux) |
| NaviCtrl | Music player for Navidrome servers | [NaviCtrl](https://github.com/VoidedKN0X/NaviCtrl) | [NaviCtrl-Linux](https://github.com/VoidedKN0X/NaviCtrl-Linux) |
| NtfyCtrl | Shared ntfy push service for the Ctrl apps, with topics and history | – | [NtfyCtrl-Linux](https://github.com/VoidedKN0X/NtfyCtrl-Linux) |
| PaperCtrl | Scan and browse documents on Paperless-ngx | [PaperCtrl](https://github.com/VoidedKN0X/PaperCtrl) | [PaperCtrl-Linux](https://github.com/VoidedKN0X/PaperCtrl-Linux) |
| PrintCtrl | Bambu Lab printers through Bambuddy, and Spoolman spools | [PrintCtrl](https://github.com/VoidedKN0X/PrintCtrl) | [PrintCtrl-Linux](https://github.com/VoidedKN0X/PrintCtrl-Linux) |
| ProxCtrl | Manage your Proxmox VE server | [ProxCtrl](https://github.com/VoidedKN0X/ProxCtrl) | [ProxCtrl-Linux](https://github.com/VoidedKN0X/ProxCtrl-Linux) |
| RecorderCtrl | Private, offline voice recorder | [RecorderCtrl](https://github.com/VoidedKN0X/RecorderCtrl) | [RecorderCtrl-Linux](https://github.com/VoidedKN0X/RecorderCtrl-Linux) |
| ReelCtrl | Video and music player for the files on your phone and network streams | [ReelCtrl](https://github.com/VoidedKN0X/ReelCtrl) | [ReelCtrl-Linux](https://github.com/VoidedKN0X/ReelCtrl-Linux) |
| RideCtrl | Offline maintenance, fuel and mod log for your vehicles | [RideCtrl](https://github.com/VoidedKN0X/RideCtrl) | [RideCtrl-Linux](https://github.com/VoidedKN0X/RideCtrl-Linux) |
| SeerrCtrl | Request movies and shows on Seerr / Jellyseerr | [SeerrCtrl](https://github.com/VoidedKN0X/SeerrCtrl) | [SeerrCtrl-Linux](https://github.com/VoidedKN0X/SeerrCtrl-Linux) |
| SendCtrl | Send files and text to nearby devices with LocalSend | [SendCtrl](https://github.com/VoidedKN0X/SendCtrl) | [SendCtrl-Linux](https://github.com/VoidedKN0X/SendCtrl-Linux) |
| ShutterCtrl | Remote control and photo transfer for Canon cameras | [ShutterCtrl](https://github.com/VoidedKN0X/ShutterCtrl) | – |
| SkyCtrl | Weather, air quality, pollen and warnings for your places | [SkyCtrl](https://github.com/VoidedKN0X/SkyCtrl) | [SkyCtrl-Linux](https://github.com/VoidedKN0X/SkyCtrl-Linux) |
| SoundCtrl | JBL headphones and speakers, without the account | [SoundCtrl](https://github.com/VoidedKN0X/SoundCtrl) | – |
| SumCtrl | Offline calculator, unit converter and work tools | [SumCtrl](https://github.com/VoidedKN0X/SumCtrl) | [SumCtrl-Linux](https://github.com/VoidedKN0X/SumCtrl-Linux) |
| SynapseCtrl | Administer your Matrix Synapse server | [SynapseCtrl](https://github.com/VoidedKN0X/SynapseCtrl) | [SynapseCtrl-Linux](https://github.com/VoidedKN0X/SynapseCtrl-Linux) |
| TalkCtrl | Cardo intercom settings, radio and updates | [TalkCtrl](https://github.com/VoidedKN0X/TalkCtrl) | – |
| TapoCtrl | Tapo plugs, bulbs and cameras on your home network | [TapoCtrl](https://github.com/VoidedKN0X/TapoCtrl) | [TapoCtrl-Linux](https://github.com/VoidedKN0X/TapoCtrl-Linux) |
| TextCtrl | Private SMS and MMS messaging | [TextCtrl](https://github.com/VoidedKN0X/TextCtrl) | – |
| TrueCtrl | Monitor and manage your TrueNAS server | [TrueCtrl](https://github.com/VoidedKN0X/TrueCtrl) | [TrueCtrl-Linux](https://github.com/VoidedKN0X/TrueCtrl-Linux) |
| TubeCtrl | YouTube without ads, with SponsorBlock, Return YouTube Dislike and DeArrow | [TubeCtrl](https://github.com/VoidedKN0X/TubeCtrl) | [TubeCtrl-Linux](https://github.com/VoidedKN0X/TubeCtrl-Linux) |
| VaultCtrl | Bitwarden and Vaultwarden password manager | [VaultCtrl](https://github.com/VoidedKN0X/VaultCtrl) | [VaultCtrl-Linux](https://github.com/VoidedKN0X/VaultCtrl-Linux) |
| WakeCtrl | Keep the screen awake, per app or while charging | [WakeCtrl](https://github.com/VoidedKN0X/WakeCtrl) | – |
| WrtCtrl | Manage your OpenWrt router | [WrtCtrl](https://github.com/VoidedKN0X/WrtCtrl) | [WrtCtrl-Linux](https://github.com/VoidedKN0X/WrtCtrl-Linux) |

## License

GPL-3.0, like CameraCtrl. QR codes and barcodes are decoded with [rxing](https://github.com/rxing-core/rxing)
(the Rust port of ZXing), under the Apache License 2.0.
