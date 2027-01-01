# SubCast

A Windows and Android podcast client for a [MinusPod](https://github.com/ttlequals0/MinusPod) server.
It also works without one, straight from the publishers.

### Windows

<img src="docs/screenshots/windows-podcast.webp" width="840" alt="SubCast on Windows: the episodes of a podcast, with the player below">

New releases lists the newest episodes of all podcasts, each with the time that was cut out of it:

<img src="docs/screenshots/windows-new-releases.webp" width="840" alt="SubCast on Windows: the newest episodes of all podcasts, with their length and the time cut">

Podcasts can be kept in folders:

<img src="docs/screenshots/windows-folders.webp" width="840" alt="SubCast on Windows: the podcasts, some of them in folders with their own color">

Each podcast has its own settings, which open beside its episodes:

<img src="docs/screenshots/windows-podcast-settings.webp" width="840" alt="SubCast on Windows: the settings of a podcast, with notifications, downloads, speed and skipped seconds">

The same panel sets several podcasts at once, here so that the server keeps only the show:

<img src="docs/screenshots/windows-many-podcasts.webp" width="840" alt="SubCast on Windows: three ticked podcasts and one panel with the settings for all of them">

Chapters can have pictures. Pointing at the waveform shows the picture of the chapter there:

<img src="docs/screenshots/windows-chapter-pictures.webp" width="840" alt="SubCast on Windows: the player with a picture for each chapter and a preview above the waveform">

"Choose" picks which chapters play. What is skipped is grey in the list and on the waveform:

<img src="docs/screenshots/windows-choose-chapters.webp" width="840" alt="SubCast on Windows: a tick for each chapter, two of them skipped and grey on the waveform">

Missed ads are marked on the waveform. The part around the ad is shown large, with the whole episode below it. The dashed part is one that the app suggests:

<img src="docs/screenshots/windows-missed-ads.webp" width="840" alt="SubCast on Windows: marking missed ads on the waveform in the player">

The same place as a spectrum, which one icon switches on. The music under the ad stands out, and what was heard is grey:

<img src="docs/screenshots/windows-spectrum.webp" width="840" alt="SubCast on Windows: a podcast above, and the spectrum of a missed ad and of the whole episode in the player">

An episode's page shows what the server is doing to it:

<img src="docs/screenshots/windows-steps.webp" width="840" alt="SubCast on Windows: the steps the server takes to remove the ads from an episode">

The Processing page starts with what went wrong, then shows what the server is working on and its background jobs:

<img src="docs/screenshots/windows-processing.webp" width="840" alt="SubCast on Windows: failed episodes, a podcast that doesn't update, two episodes being processed and the background jobs of the server">

The server history lists every run, with its log:

<img src="docs/screenshots/windows-server-history.webp" width="840" alt="SubCast on Windows: the episodes the server processed, with ads, duration, cost and problems, and buttons to show or save the log">

A YouTube link pasted into Discover shows the video, which can be saved as an episode:

<img src="docs/screenshots/windows-youtube.webp" width="840" alt="SubCast on Windows: a YouTube video found by its link, with a button to save it as an episode">

The server's settings are in the app too, here those for YouTube podcasts:

<img src="docs/screenshots/windows-server-settings.webp" width="840" alt="SubCast on Windows: the SponsorBlock settings of the server, with the switch to cut known ads while waiting">

They also say what happens to your corrections when an episode is processed again:

<img src="docs/screenshots/windows-corrections.webp" width="840" alt="SubCast on Windows: the settings for learning ads, with the choice to keep or delete corrections when an episode is processed again">

"Where podcasts come from" in the settings chooses between a MinusPod server and the publishers:

<img src="docs/screenshots/windows-source.webp" width="840" alt="SubCast on Windows: the setting for where podcasts come from, a MinusPod server or the publishers, with a button to bring the podcasts along">

Without a server, the SubCast sync service keeps the followed podcasts the same on all devices:

<img src="docs/screenshots/windows-sync.webp" width="840" alt="SubCast on Windows: the Sync page without a MinusPod server, with a button to share a podcast that has a personal address too">

### Android

<img src="docs/screenshots/android-podcast.png" width="270" alt="SubCast on Android: a podcast and its episodes"> <img src="docs/screenshots/android-new-releases.webp" width="270" alt="SubCast on Android: new releases, with the time cut from each episode"> <img src="docs/screenshots/android-player.webp" width="270" alt="SubCast on Android: the player with the pictures of the chapters"> <img src="docs/screenshots/android-choose-chapters.webp" width="270" alt="SubCast on Android: choosing which chapters play"> <img src="docs/screenshots/android-missed-ads.webp" width="270" alt="SubCast on Android: marking missed ads on the waveform"> <img src="docs/screenshots/android-spectrum.webp" width="270" alt="SubCast on Android: the player with the spectrum in place of the waveform"> <img src="docs/screenshots/android-steps.webp" width="270" alt="SubCast on Android: the steps the server takes to remove the ads from an episode"> <img src="docs/screenshots/android-youtube.webp" width="270" alt="SubCast on Android: saving a video shared from the YouTube app"> <img src="docs/screenshots/android-source.webp" width="270" alt="SubCast on Android: the setting for where podcasts come from"> <img src="docs/screenshots/android-sync.webp" width="270" alt="SubCast on Android: the Sync page without a MinusPod server">

### Parts of this project

- `crates/minuspod-core`: API client, download store and delete logic. No UI code.
- `crates/subcast-desktop`: the iced app.
- `crates/subcast-mobile`: `minuspod-core` for Kotlin, through UniFFI.
- `android`: the Android app, in Kotlin with Compose and Media3.
- `crates/subcast-sync`: optional service that syncs progress between devices, for Docker. For a
  MinusPod older than 2.107.1, as newer ones sync by themselves, and for apps without a server. Its
  [README](crates/subcast-sync/README.md) says how to run it.
- `crates/listening-protocol`: what the app and the service say to each other
  ([description](docs/listening-sync.md)).
- `install-sync.cmd`: builds and starts that service on Windows with Docker Desktop, then shows its token.

Version 0.2.4 is on the [releases page](https://github.com/GarmonBz/SubCast/releases).

    cargo run
    cargo test
    cargo run -- --check   # read-only report on how the saved server answers

If linking fails with LNK1104, the folder path is too long for Windows. Build somewhere shorter with
`cargo run --target-dir C:\some\short\path`.

## Android

Needs JDK 21, the Android SDK with NDK 30.0.16248370, Gradle 9.9.4 and
`rustup target add aarch64-linux-android x86_64-linux-android`. Gradle builds the Rust part and its Kotlin
bindings itself.

    cd android
    gradle :app:assembleRelease :app:testDebugUnitTest

On Windows the path has to be short here too; `CARGO_TARGET_DIR` moves Rust's part of it. The release build is
signed with the debug key of the PC that builds it, which is fine for testing and not for publishing.

The token is encrypted with a key from the Android key store. Certificates that the user has installed on the
phone are trusted, and plain http works, because servers at home often have nothing else.

Each podcast has its own settings (`Shows.kt`): notifications, adding new episodes to Up next, automatic
downloads, speed and effects, seconds to skip at the start and end, and archiving. WorkManager looks for
new episodes about once an hour, also while the app is closed (`News.kt`). An episode counts as new when the
server has it without ads. The playback settings follow the listener to other phones that
sync. Notifications, automatic downloads and adding to Up next are chosen on each phone.

Podcasts can be put into folders (`Folders.kt`) and shown as tiles in three sizes, a list or a list with
details, with a dot or the number of unplayed episodes. The buttons on the player can be rearranged; the rest
are behind More (`Actions.kt`).

Outside its own screens:

- Podcast, episode and player share one layout: a round play button with named icons, and no row that scrolls
  sideways. Notes, chapters, transcript and bookmarks are in a panel that is pulled up from below the player.
- Download works for episodes that still have ads (`Expected.kt`): the server removes them first, then the
  phone downloads by itself. While the app is closed, WorkManager looks again after 5 minutes, then with
  growing breaks. The podcast screen can fetch the newest 1, 3, 5 or 10 at once.
- Widgets (`Widgets.kt`): one receiver draws the player for whatever size the widget has, from a cover with a
  button up to the player with Up next below.
- Android Auto and voice (`Browse.kt`): the player service is also a media library. Only the car, Google's
  assistant and trusted controllers may look into it, and they choose by id, never by address. Android Auto
  hides apps that are not from Play Store until "Unknown sources" is on in its developer settings.
- Chromecast (`Casting.kt`, `Relay.kt`): a Chromecast cannot sign in to the server, so the phone hands it the
  audio and the cover over the Wi-Fi, each at a random address. The token stays on the phone.
  Trim silence and volume boost do not work there. Not tried with a real Chromecast yet.

## Without a server

"Where podcasts come from" in the settings of both apps chooses between a MinusPod server and the publishers
themselves. Each has its own podcasts, lists and downloads, so changing over loses nothing. "Bring my podcasts
along" copies the podcasts of the server, with stars and progress where the episodes match.

- The app reads the feeds itself (`publishers.rs` in the core) about once an hour. Whatever only a server can
  do is left out, and the ads stay in.
- Publishers see the address of each device. The address of a private feed can hold a personal key, so the
  apps never show or log it.
- The SubCast sync service keeps the followed podcasts, progress and everything else the same on all devices. A
  podcast whose address seems to hold a personal key stays on its device until "Share too" on the Sync page is pressed.
- Both apps play MP3, AAC and M4A. On Windows, HE-AAC (a kind for very low bit rates) sounds duller than it should,
  and xHE-AAC, Opus and surround sound do not play.

## Play before processing is done

MinusPod 2.107 can remove the ads while somebody listens. It is off at first. Turn it on in the Windows app
under Settings, "New episodes and queue", tab "Play now"; a podcast can differ in its own settings.
Episodes that are not processed then have a "Play now" button in both apps.

- The app reads the preview as it is made (`early.rs` in the core). Dots in the player stand for what is not
  there yet, and jumps only lead to what is.
- An ad can slip through, so it is marked "Preview" and cannot be downloaded or cast.
- MinusPod processes the episode fully afterwards. The app changes to that version the next time the episode
  is played, and goes on at the same words.

## Windows

The MinusPod password is used once, to create an API token named after this PC, and is not saved. The
token is kept in Windows Credential Manager and can be revoked in MinusPod under Settings, Security. Everything else is in `%LOCALAPPDATA%\SubCast`;
set `SUBCAST_DATA_DIR` to use another folder.

The app was first called MinusPlay. Its folder and token are taken over at the first start; close the
old version before that.

Progress is saved on this PC first and synced when a server is there: the one set on the Sync page, or
else MinusPod itself, which can do it from version 2.107.1 on. Changes go out after a few seconds, others'
changes come in every 30 seconds. Who has the sync service keeps it until pressing "Switch to MinusPod" on
the Sync page of each device, and can go back there. Clearing the listening data in MinusPod also clears
positions, played marks and Up next in SubCast.

What was started last on one device is ready in the player of the others after their next sync, paused and at
the same place, so listening goes on there with one click. Nothing that plays is ever interrupted by that, and
own files stay out of it.

Episodes play from the file on this PC if there is one, and are streamed from the server otherwise. Both
share one position. Stars, bookmarks, playlists, history, the archive and what was deleted from the server are
synced too. The downloads stay on this PC.

Each podcast has its own settings, which open beside its episodes (`shows.rs`, `panel.rs`), and podcasts can be
put into folders (`folders.rs`). Folders, speed and effects, skipped seconds and archiving are the same on all
devices that sync. Notifications, automatic downloads and adding to Up next are chosen on each PC and kept in
`podcasts.json`.

SubCast looks for new episodes about once an hour, and soon after the server has finished one (`news.rs`). It
does so while it is open. With "Keep running in the background" in the settings, closing the window leaves it
beside the clock (`tray.rs`); right-click the icon there and choose "Quit SubCast" to end it, also before you run
an installer by hand.

The star beside an episode keeps it on the Starred page until the star is taken away.

Deleting asks nothing: the plain trash can deletes from this PC, the one with a server on it from the
server. Removing a whole podcast can be undone for 8 seconds, and only then is the server told.

## When the server cuts again

MinusPod may go over an episode again by itself and find more ads. The apps note the length and the cuts of
every version they come across (`versions.rs` in the core). The length saved with a position tells which
version it belongs to, so it can be moved to the same words in the new one. They look when an episode is
played on and while it plays from the server. A downloaded copy keeps its own cuts.

A bookmark also keeps where it is in the original, and is shared that way. Each device works out from there
where it is in the version it plays.

## Cut review

Both apps list what the server took for ads (`crates/minuspod-core/src/review.rs`): what it held back because it
was not sure, what it cut and what it left in. A passage is played from the original audio, which the server
keeps only for some time. A decision is noted on the server at once. The audio changes when the noted
decisions are applied, which cuts those episodes again. Servers without these calls answer 404, and the
page says so. Only tried with a stand-in for the server so far.

## Telling the server what to do

- **Settings for many podcasts at once:** tick podcasts on the Podcasts page and press "Podcast settings". The panel sets what the server does with them, such as "Keep only the show", and how the app treats them, with Undo. Only what you change is set. Under Settings, "Podcasts you add" chooses what the server does with podcasts that you add in the Windows app.
- **Even out loudness:** in the "…" menu of a finished episode, in both apps. The server cuts the episode again and evens out how loud it is. Until it is done, the podcast has that setting on, and then gets its old one back. A downloaded copy is replaced. It needs the original, which the server keeps unless told otherwise. Cutting the episode again later undoes it.
- **Mark missed ads:** the scissors in the player. The app outlines stretches of the waveform that may be ads: those the server was not sure about, those with words that ads use (in English), and those that are clearly louder or quieter than the rest. Click the ones that are ads, or press "Mark here" while one plays. Drag the edges, check them with "Hear the edges", name the sponsor and cut them all at once. When the server is done, the player goes on in the new audio at the same words.
- **Mark a missed ad in close-up:** in the menu of the episode that is playing. The app finds the place in the original audio. Set both ends, name the sponsor, then cut it now or only mark it. The server needs a transcript of the original for this.
- **Spectrum view:** a switch in the player and in the close-up shows the sound by pitch and loudness instead of the waveform, in the same colours for every podcast. What you have heard turns grey, except in the close-up. Music under an ad stands out in it. The whole episode needs a download; the close-up also works while streaming. Also under Settings, Appearance.
- **Redo the cuts:** in an episode's menu. Cut again, look for ads again, start over, or start over without what the server learned.
- **Check for new episodes:** on a podcast, on New releases, and in the podcast menus.
- **Progress of an episode:** its page lists the steps the server takes to remove the ads and shows how far
  it is, or the place in the server's queue. MinusPod gives no estimate, so only the time so far is shown.
- **What went wrong (Windows):** the page with the server's jobs starts with failed episodes, why they failed and
  whether the server tries again by itself, and with podcasts it could not read three times in a row. Each can be
  tried again there. Nothing is shown if all is well.
- **Background jobs (Windows):** what the server does by itself, folded at the end of the same page, with the last run
  of each. Some can be started there. One that failed also shows at the top. Needs MinusPod 2.107 or newer.
- **Queue order:** the arrows on the page with the server's jobs put a waiting episode first or last.

## What the server did

An episode's page lists what MinusPod did with it: what was cut or left in and why, warnings when a check was
incomplete, each processing run with its steps, AI cost and log, and the transcript from before the cuts. A
podcast's page tells when it was last checked and is checked next, failures, episodes by state, and where its
ads usually start. `crates/minuspod-core/src/work_done.rs` words it for both apps.

## Updates

Both apps ask GitHub for this project's latest release: on Windows at the start and every 6 hours, on Android
when the app is opened, at most every 6 hours. The request says which SubCast version asks, and nothing about the server or the library. If there is a newer one,
the Podcasts page shows a button at the top; nothing is downloaded before it is pressed. The file is only used
if it has the size and SHA-256 that GitHub lists.

- Windows, installed: runs the new installer, then SubCast opens again.
- Windows, the program alone: replaces its own file, then opens again.
- Android: hands the APK to Android, which asks before it installs. The first time it also wants SubCast to be
  allowed to install apps. The APK must be signed with the same key as the installed one.

A release therefore needs a tag like `v0.2.4` and files named `SubCast-Setup.exe`, `SubCast.exe` and
`SubCast.apk`. For tests, build with `SUBCAST_TEST_UPDATES=http://127.0.0.1:18097` to ask another address, and
never publish such a build. Version 0.1.2 and older do not have this button.

## Windows installer

`installer/subcast.iss` makes `SubCast-Setup.exe` with [Inno Setup 6](https://jrsoftware.org/isinfo.php):

```
cargo build --release -p subcast-desktop
ISCC /DVersion=0.2.4 installer\subcast.iss
```

`/DExe=` names the program file if it is not in `target\release`. The result is in `installer\Output`.
It installs for the current user, without an administrator, and updates an older version in place.
Uninstalling leaves settings, downloads and the listening history in `%LOCALAPPDATA%\SubCast`.

## Server settings in the Windows app

Settings has a second tab, "Your MinusPod server": 18 areas with everything the API offers to an app, and a search
over all of them. The menu of a podcast has "Server settings", the menu of an episode "Server tools".

Pages with numbers show the useful ones first (`tiles`, `lines`, `state` and `chart` in `server.json`, drawn by
`status_view.rs`). The whole answer of the server is below them under "Technical details".

- The pages are not written by hand. `crates/minuspod-core/src/server.json` lists areas, tabs, fields and
  actions with the calls behind them, `admin.rs` turns them into requests, and `server.rs` and `server_view.rs`
  in the Windows app draw them. A new setting of MinusPod is an entry in that file.
- Saving sends only what was changed. Actions that lose something wait 8 seconds for "Undo".
- MinusPod keeps some things for its own web page and refuses them to a token: the password, API tokens, the
  encryption key, the base URL, backups of settings to restore, and Culvert. The app says so and opens that page.
- `every_setting_arrives_on_a_real_server` in `crates/minuspod-core/tests/admin.rs` changes every switch,
  choice and number on a MinusPod with test data, reads it again and puts it back. It only accepts 127.0.0.1.

## Playlists, search and statistics

Both apps do this the same way; the code is `crates/minuspod-core/src/library.rs`.

- Smart playlists and the search over all podcasts use an index of every episode in `library.db`. It is
  read again every 30 minutes, or 5 while playlists are open, and only for podcasts that changed.
- The search shows what the index knows at once. The server's own search, which also looks in the
  transcripts, and its podcast search follow when the typing pauses.
- Statistics are added up over all devices that sync. Time spent on own files counts only on the device that has them.
- Chapters can have pictures. The player shows the one of the current chapter with the podcast's cover in the
  corner, and pointing at the waveform shows the others. They come from the publisher: those inside the audio
  through the server (MinusPod 2.107.1 or newer), those the publisher links to straight from its site, which
  then sees the device's address. Chapters that MinusPod writes itself have none.
- "Choose" above the chapters picks which of them play. The three dots there always skip a chapter with that name
  in the podcast; its settings list those names. Going to a skipped chapter plays it anyway. Synced between devices.
- The sleep timer (the moon by the player) stops after some minutes, or at the end of the chapter or of one or
  more episodes. The minutes only count while something plays, and the sound fades over the last ten
  seconds. Android also has a time of day and several chapters.
- Trim silence, next to the speed and in the settings, shortens long pauses. The PC does it in
  `crates/subcast-desktop/src/trim.rs`, Android with the player's own silence skipping, so the two do
  not cut exactly the same. The time saved has its own line in the statistics.
- Volume boost, below Trim silence, makes quiet voices up to 11 decibels louder and loud ones hardly at
  all. `boost.rs` and `Boost.kt` do the same sums, so change both.
- Settings, Appearance has the theme and the accent color: blue, green, red or purple. Each device
  keeps its own choice. With purple, cuts are blue instead of violet.
- Statistics start with the first version that has them. The time saved by removed ads is estimated:
  each episode's cut ads count as if they were spread evenly over it.
- Own files are copied into the app. The server and the sync service never hear of them.

Where things come from:

- Adding a podcast in Discover subscribes the MinusPod server to its feed.
- A YouTube link in the search box of Discover becomes an episode (`videos.rs`), and a channel or playlist
  a podcast. On Android, the YouTube app can also share a video to SubCast. The MinusPod server looks it up
  and gets the sound; the app only loads the thumbnail from YouTube. Needs MinusPod with YouTube turned on,
  which the app offers to do.
  A saved video is processed at once. Without captions on YouTube, MinusPod leaves its ads in unless
  "Transcribe without captions" is on in the server's YouTube settings.
- A click on a podcast in Discover or the search shows it before it is added (`preview.rs`): description,
  website, episodes with their notes, and the chart of its category. This comes from the publisher's own feed,
  so the publisher sees the address of the device, as with any podcast app. MinusPod is not asked.
- Discover starts with podcasts of the same categories as followed ones (`suggest.rs`), others each day. The
  categories come from the MinusPod server. Apple is asked for a category's chart and never hears what is followed.
- Discover's charts, categories and covers come straight from Apple's public podcast directory. Only the
  chosen category and podcast numbers are sent there, never the server's address or token. The search
  box asks the MinusPod server.
- Author, categories, people and similar tags come from the feed the server makes for podcast apps
  (`/{slug}`), because the API leaves them out for subscribed podcasts. Notes, chapters and transcripts
  come from the API. Details of opened and downloaded episodes are kept in `library.db` for use offline.

The icon is `assets/icon.png`. `assets/windows` is built into the app. `assets/android/res` is where the
Android app's adaptive and themed icons come from.

## Licence

SubCast may be used, changed, forked and shared freely, also at work or in a company. The one thing that is
not allowed is selling it: nobody may charge for SubCast, for a changed version, or for a service that is
mostly SubCast. The terms are the MIT License with the Commons Clause, in [LICENSE.md](LICENSE.md), which
has to stay with every copy.

The libraries SubCast uses keep their own licences. Both apps show them under Settings, Licences.
`tools/licences.py` collects them again after a library was added or updated.
