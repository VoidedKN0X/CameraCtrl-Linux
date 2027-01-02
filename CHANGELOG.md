# Changelog

What changed in each release of CameraCtrl for Linux, newest first. Every release on the [Releases page](https://github.com/VoidedKN0X/CameraCtrl-Linux/releases) has the same notes, with the download and its SHA-256.

This file follows the release list in the app's AppStream metadata (`data/com.vknxworks.CameraCtrl.metainfo.xml`), which is what GNOME Software shows.

## v1.0.27 (2027-01-02)

**Under the hood:** the libraries for the connection to the keyring are up to date.

## v1.0.26 (2027-01-01)

**Long messages with large text.** With the text twice as large, or in a narrow window, a long message at the bottom keeps its first and last line. In German, French and Dutch, long words in messages are split where they should be.

**Settings in German.** The word for the volume keys no longer makes the page wider than a narrow screen.

Seen on a PC with the phone's system and a test picture instead of a camera: the longest messages in German and French on a screen of 360 points, in normal and double text; 8 pages in German and French on that screen, also with larger text; 400 starts, half of them on one processor core and half of them with the app lock on. On a Fairphone 6, also with the test picture: the update from the version before with a PIN, a wrong and the right PIN, and five locked starts. Nothing that touches taking pictures was changed.

## v1.0.25 (2027-01-01)

**No hidden leftovers of a timelapse.** When the phone went off during a timelapse video, a hidden file that nothing can play stayed in the CameraCtrl folder of your videos. CameraCtrl now removes such a file once nothing has written to it for a day. Only files with exactly that hidden name are removed.

**Smaller things.** A French title that was too long is shorter. In German, French and Dutch the zoom, the shutter time and the sensor size are written with a comma.

**Settings saved for the first time are always kept.** Rarely, a file that was read at the very moment it was first saved counted as unreadable until the next start. That was found in a test, never seen in the app.

Seen on a PC with the phone's system and a test picture instead of a camera: 8 pages in German and French on a screen of 360 points, also with larger text; starting with the app lock's file cut short, missing and damaged: CameraCtrl stayed locked; in a test, only an old file with exactly that hidden name was removed; 400 starts, half of them on one processor core and half of them with the app lock on. On a Fairphone 6: the update from the version before with a PIN, a wrong and the right PIN, and five locked starts. Not seen on the phone itself: a leftover of a timelapse.

## v1.0.24 (2026-12-31)

**A video is no longer lost when CameraCtrl ends while recording.** Closing the window, quitting or shutting down during a recording left a file no player could open. All versions up to 1.0.22 had this, and CameraCtrl can't repair a video that is already broken. Now CameraCtrl finishes the video first, and a timelapse video as well, and then ends; opened again meanwhile, it simply goes on.

**Videos no longer hang on the sound.** When the phone's sound service doesn't answer or stops, a video could stand still or come out broken. Now the video goes on without the sound: without a microphone from the start, or up to the point where the sound stopped coming. CameraCtrl says so while recording and when the video is saved. Once the sound has stopped, it isn't taken up again in the same video.

**The picture goes on while a recording starts.** At every start CameraCtrl stood still for about a third of a second, and for seconds when the sound service was silent. Until the video really runs, its button is dimmed and does nothing; leaving CameraCtrl or locking it in that moment starts nothing and leaves no file.

A small point: for the last video's picture, small H.264 films of one kind (baseline profile, level 3) are now read by the processor. The Fairphone 6's video chip gives no picture for those after a jump, as seen in other apps.

Seen on a PC with the phone's system, with made-up pictures and a test sound service: no service, one that doesn't answer from the start, no microphone, one that stops answering halfway, at the very end, or ends, another microphone chosen halfway (the sound goes on), and a busy processor (no sound lost by mistake). Also there: the window closed, CameraCtrl quit and ended from outside while recording a video and a timelapse, opened again while a video was still being saved, the button pressed twice, and leaving, closing and locking while a recording starts. Every video was read to its end by a second program. Every page in German and French on a screen of 360 points; the settings page at rest with at most 10 ms of processor time in 30 seconds; the message about the sound in German and French with large text. On a Fairphone 6: the update from 1.0.22 with a PIN, a wrong and the right PIN, three fresh starts, and three short videos from CameraCtrl's own test picture with a test tone, one of them ended by closing the app from outside; at a start the window stood still for about a third of a second before and for under a tenth now (two starts each). Not tried: a real camera, a real microphone, and that kind of film in CameraCtrl itself.

## v1.0.23 (2026-12-31)

**A video is no longer lost when CameraCtrl ends while recording.** Closing the window, quitting or shutting down during a recording left a file no player could open. All earlier versions had this, and CameraCtrl can't repair a video that is already broken. Now CameraCtrl finishes the video first, and a timelapse video as well, and then ends; opened again meanwhile, it simply goes on.

**Videos no longer hang on the sound.** When the phone's sound service doesn't answer or stops, a video could stand still or come out broken. Now the video goes on without the sound: without a microphone from the start, or up to the point where the sound stopped coming. CameraCtrl says so while recording and when the video is saved. Once the sound has stopped, it isn't taken up again in the same video.

**The picture goes on while a recording starts.** At every start CameraCtrl stood still for about a third of a second, and for seconds when the sound service was silent. Until the video really runs, its button is dimmed and does nothing; leaving CameraCtrl or locking it in that moment starts nothing and leaves no file.

A small point: for the last video's picture, small H.264 films of one kind (baseline profile, level 3) are now read by the processor. The Fairphone 6's video chip gives no picture for those after a jump, as seen in other apps.

Seen on a PC with the phone's system, with made-up pictures and a test sound service: no service, one that doesn't answer from the start, no microphone, one that stops answering halfway, at the very end, or ends, another microphone chosen halfway (the sound goes on), and a busy processor (no sound lost by mistake). Also there: the window closed, CameraCtrl quit and ended from outside while recording a video and a timelapse, opened again while a video was still being saved, the button pressed twice, and leaving, closing and locking while a recording starts. Every video was read to its end by a second program. Every page in German and French on a screen of 360 points; the settings page at rest with at most 10 ms of processor time in 30 seconds; the message about the sound in German and French with large text. On a Fairphone 6: the update from 1.0.22 with a PIN, a wrong and the right PIN, three fresh starts, and three short videos from CameraCtrl's own test picture with a test tone, one of them ended by closing the app from outside; at a start the window stood still for about a third of a second before and for under a tenth now (two starts each). Not tried: a real camera, a real microphone, and that kind of film in CameraCtrl itself.

## v1.0.22 (2026-12-31)

**Fixed:** **A picture of your last video.** On the Fairphone 6 the round button next to the shutter stayed a plain video sign after a 4K video was recorded. It shows a picture of the video now. After a window to save a file, the app could now and then close by itself; that is fixed. Tested on a Fairphone 6 with a test picture instead of the camera: a 4K video recorded and its picture on the button, and the update from 1.0.21 with a PIN. On a PC with the phone's system: 400 starts with and without a PIN, settings exported and imported. Not tried: the real camera.

## v1.0.21 (2026-12-31)

**Fixed: "Profile" after turning the phone back upright.** On a narrow screen with large text, the page stayed a little wider than the screen after the phone had been on its side. It now fits again.

Checked on a PC with the phone's system and made-up data: eight pages turned on their side and back, in German at twice the text size, on screens of 405 and 360 points. On a Fairphone 6: updated from the last version with an app PIN, a wrong and the right PIN, five starts. Not tried: turning the phone itself.

## v1.0.20 (2026-12-30)

When another app asks for a photo and the text is large, Retake and Use photo go one below the other when they don't fit side by side; before, the page was wider than the screen in German. The last line of a list to choose from no longer stands on the edge of the screen. Dragging on a text that can be marked should now scroll the page (not tried with a finger). Checked on a Fairphone 6 with made-up data and a test build of the same code: updated from 1.0.19 with a PIN, PIN changed, after a restart the old one is refused and the new one opens; a photo taken for another app, with Retake and Use photo tapped at twice the text size, and a list to choose from opened. On a PC with the phone's system: every page in German and French at twice the text size, and 100 starts with and without a PIN. Not tried: turning the phone itself, a real finger.

## v1.0.19 (2026-12-30)

With the phone on its side, the page for your PIN goes back to its top after a wrong PIN, so you see "Wrong PIN" or how long to wait. Before, that text stayed out of sight when you had scrolled down to the lower digits. When the phone asks for the keyring's password while the app is locked, you can type your PIN meanwhile: the page says that it waits and opens by itself once you've answered. When you close the question for the phone's password after "Forgot PIN?", CameraCtrl says that nothing was deleted and you can go on with your PIN. Pro mode fits the screen: at a large text size or with long words the row of settings can be moved sideways, and with the phone on its side the slider can be reached. "AUTO" and "AF" go out when you set a value by hand. Checked on a Fairphone 6 with made-up data and a test build of the same code: updated from 1.0.18 with a PIN, a wrong PIN refused, "Forgot PIN?" refused, PIN changed, after a restart the old one is refused and the new one opens. There too, with a test picture instead of the camera: Pro mode at twice the text size in German, exposure time and focus set by hand. On a PC with the phone's system: the lock page on its side at two text sizes with wrong PINs, the wait and the right PIN, "Forgot PIN?" in every way with a stand-in for the phone's password, Pro mode with a test picture instead of the camera in German at twice the text size, upright and on its side: the five settings, their sliders and a photo, the PIN typed while the keyring's question is up, and 100 starts with and without a PIN. Not tried: turning the phone itself, a real finger.

## v1.0.18 (2026-12-29)

HEVC videos can be recorded on phones and PCs without an encoder chip for it. Before, CameraCtrl said "Couldn't save. Try again." there and recorded nothing. Where there is no HEVC encoder at all, it records H.264 as before.

**Better:** in very low windows, such as on a phone on its side, the pages scroll to their end.

Checked on a Fairphone 6 with a test picture instead of the camera and a test build of the same code: update from 1.0.17 with a PIN, a wrong PIN refused, a short video, large text. On a PC with the phone's system: an HEVC video in 4K with the right colours and length that plays, H.264 without the HEVC encoder, the pages on their side and upright in two text sizes. Not tried: the real camera, turning the phone itself and a real finger with this version.

## v1.0.17 (2026-12-28)

**Better:** with the phone on its side the controls stand beside the picture, so the picture keeps its height and the shutter is always in reach. Long buttons and answers are shown whole at a large text size.

**Fixed:** the app PIN survives a change of the phone's keyring service (from gnome-keyring to oo7). Before, a PIN changed after such a switch could end up in the keyring twice. Also closed: in rare cases a check at the start could keep the app from opening (seen in another Ctrl app, not in this one).

Checked on a Fairphone 6 with a test picture in place of the camera: a photo, large text, update from 1.0.16 with a PIN, PIN changed, old PIN refused. The pages on their side, and a photo and a video while turning, were checked on a PC with the phone's system.

## v1.0.16 (2026-12-27)

Exporting your settings over an older file: when the new one can't be saved, for example because the folder can't be written, the old file now stays whole. On the interval page the chosen value could end up outside the screen after a tap; it now stays in view, also when you open the page again. Fingerprint unlock: only the fingers that are enrolled when you turn it on open the app; after one is added or removed the app asks for your PIN. If you already use it, the app asks for your PIN once after this update. When you leave Settings while the app waits for your finger, the reader is given back and nothing is turned on. If the app locks while you change your PIN, it asks for the current PIN again. At large text, the buttons, the version line, your phone's name on the profile page and the PIN keys now fit the screen. Tried on a Fairphone 6 (the update, the lock, the interval page, large text) and on a PC with the phone's system (the export, all languages), with a test pattern instead of the cameras and a stand-in for the fingerprint reader; a real finger was not tried.

## v1.0.15 (2026-12-26)

**Fixed:** CameraCtrl now says so when a setting can't be saved, for example because the phone's storage is full, also after importing a settings file. Long messages were cut off; now they wrap. After you left a PIN page without entering the PIN, Settings could show a switch, such as the one for the app lock or the fingerprint, in the wrong position until you opened the page again; now it shows what is really set. Turning on fingerprint unlock asks for your PIN first. Leaving the page while the PIN is being checked changes nothing. Tried on a Fairphone 6 with a test pattern instead of the cameras and a stand-in for the fingerprint reader; a real finger was not tried.

## v1.0.14 (2026-12-25)

The keys of the PIN page stay in place while its text changes; at large text, taps could miss. The shutter sound now reaches the phone's feedback service, which refused it before. New: short vibrations on tabs, switches and PIN keys, and a firmer one for a wrong PIN, in the same places as on Android. They follow the phone's own feedback setting. What a keyring that doesn't answer or a damaged file means for the app lock is told in the PIN page itself. Tested with a test picture instead of the real cameras; fingerprint not tried.

## v1.0.13 (2026-12-25)

Security: while CameraCtrl is locked, open menus and windows are hidden too. They come back when you unlock it.

## v1.0.12 (2026-12-24)

**Changed:** Settings no longer shows five switches that did nothing on a Linux phone (maximum resolution, zero shutter lag, Ultra HDR, stabilisation, 10-bit video). It now says in one place that this phone's cameras don't offer them. A settings file from Android keeps your choices.

## v1.0.11 (2026-12-23)

When camera access is switched off, the message now names a setting that exists: the phone's settings, under Privacy.

## v1.0.10 (2026-12-23)

The app lock's settings now say correctly that your phone checks the fingerprint.

## v1.0.9 (2026-12-21)

RAW photos (DNG) now start with a small preview picture, so galleries and file managers that cannot develop RAW show the photo instead of a black picture. The camera that opens first is always the main camera (it was sometimes the wide-angle one) and the lens numbers no longer change between starts.

## v1.0.8 (2026-12-18)

The app lock is harder to get around: the PIN is also tied to a secret in the phone's keyring, the lock stays on when its settings file is removed, the app locks when the phone's screen locks, and Forgot PIN asks for the phone's password first. PINs of 10 to 12 digits fit on the lock screen. Messages appear above the tab bar. The SCAN mode label is no longer half off the screen, and the viewfinder's buttons and labels are readable in the light theme. A faulty camera driver can no longer make the app read outside a picture's memory.

## v1.0.7 (2026-12-16)

Privacy and polish: data the app keeps (history, recents, saved forecasts and similar) is now encrypted at rest with a key in your keyring; GalleryCtrl no longer leaves thumbnails of vaulted or deleted photos behind; lower idle CPU in SkyCtrl; layout fixes found in the final review.

## v1.0.6 (2026-12-16)

Final review on a real phone: layout and text fixes (labels no longer cut off, in all four languages), lower idle CPU use where found, and screenshots for GNOME Software. Details in the commits.

## v1.0.5 (2026-12-15)

Fixes from a security review and testing on a real phone: the app lock checks one PIN at a time (also for Enter on a keyboard), plus app-specific fixes listed in the commits.

## v1.0.4 (2026-12-15)

Full review: memory leaks fixed, lower idle battery use, smoother scrolling with the Android blur, text grows with the system text size, no keyboard popping up on page open, a "Run in the background" switch where the app can run in the background, translations and dates in your language, and many smaller look and stability fixes.

## v1.0.3 (2026-12-14)

Screens line up with the Android app: content and top bars 20 px from both edges, no doubled top bar padding.

## v1.0.2 (2026-12-14)

The Ctrl Tonal look of the Android app 0.11: colours from one tone (colour from the system accent by default), new settings, top bars and profile page, the Spielberg easter egg (ten quick shutter taps), new app icon, system fonts.

## v1.0.1 (2026-12-14)

Photos and videos taken with the phone upright (or turned) are no longer saved upside down.

## v1.0.0 (2026-12-14)

First release.
