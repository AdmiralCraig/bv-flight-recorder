# BlightVeil Flight Recorder

A small Windows program that records where your ship flies in Star Citizen, so a fight can be
replayed in [Pilot Development](https://pilotdevelopment.space). Each pilot runs it and gets a
file. Drop everyone's files into the whiteboard together and it lines them up by the clock.

## What it does and does not do

The game can draw its own position read-out on screen (`r_DisplayInfo 3` in the console). The
recorder looks at the picture of the game window, the same way a streaming tool does, and reads
those numbers out of the top right corner.

| It does | It does not |
|---|---|
| Find the game by its window title | Open the game's process or read its memory |
| Watch the picture of the game window while the recorder is open, and read it only while recording | Read the game's files or network traffic |
| Write recordings to the folder the program is in | Keep the pictures. Each one is read and thrown away |
| Ask GitHub once, on start, what the latest release is called | Send anything about you, the game or your flights anywhere |
| Start and stop when you press its button | Watch the keyboard at all |

The whole source is here to check. `src/app.rs` holds everything that touches Windows: the window
capture, the sound and the update check. The rest reads numbers out of a picture and
writes a file.

## Using it

1. Download `bv-recorder.exe` from the [latest release](https://github.com/AdmiralCraig/bv-flight-recorder/releases/latest) and put it in a folder of its own.
2. Run it. Type your pilot name, pick your team and pick the guns you fly with. The ship is read from the game when a recording starts. Pick it by hand only if the recorder gets it wrong.
3. In the game, open the console and type `r_DisplayInfo 3`.
4. Press Start recording. Press it again to stop. A voice says which.
5. The file is in `recordings`, beside the program. Drop it into Pilot Development.

If your ship is destroyed the recording ends and saves itself.

A voice warns you five seconds into a recording that is reading no position, which nearly always
means `r_DisplayInfo 3` is not on. Another says so when a recording or a test frame was not saved.

"Save a test frame" saves one picture of the game window to `frames`, exactly as the
recorder sees it.

While recording, if no position can be read for more than a second, one picture of the game
window is kept in `frames` as `lost_...png`, at most six a recording. It shows what the recorder
could not read, so the gap can be fixed. These are the only times a picture is kept. Pictures
stay on your computer: nothing is sent anywhere. They show your whole game window, so look
before you share one.

The program is not signed yet, so Windows will warn about an unknown publisher the first time.

## What a recording holds

Position ten times a second, the direction the nose points and the roll, the moment the ship is
lost, your pilot name and team as you typed them, and your ship. The file is plain JSON, described in
[docs/timeline-format.md](docs/timeline-format.md).

## Known limits

- Windows 1440 and 2160 pixels high (1440p, 4K, 5120 by 2160) are the ones checked against real screenshots. The game sizes the text by the height of its window, and for a window higher than 1440 the recorder draws the characters itself at the size wanted, so other heights above 1440 should read too. Width makes no difference, so ultrawide screens read like any other.
- Windows lower than 1440 pixels, 1080p among them, read nothing. The text there is too small to tell one digit from another.
- There are no shortcut keys. The game kept them from arriving, so recording is started and stopped from the recorder window.
- Text over a very bright background (a sunrise, a star) cannot be told from the background. Those moments are skipped, never guessed.
- A recording stays in the space it started in. Flying from a moon out to open space ends the useful part.
- The view angles are whole degrees, and they are the camera's: look around in the cockpit and the replay's nose follows.
- A ship counts as lost when the read-out stops showing it for a second. A destroyed ship looks like that, and so does a pilot getting out of the seat.
- One life per recording. Start a new one after respawning.
- The ship is only recognised when it is one Pilot Development can draw. Any other ship keeps the one picked in the list.

## Checking a release

Releases are built by the workflow in `.github/workflows/build.yml` from the tagged source, never
on anyone's own machine. Each one carries a build attestation, which the GitHub CLI can check:

```
gh attestation verify bv-recorder.exe --repo AdmiralCraig/bv-flight-recorder
```

## Building

`cargo test` runs anywhere. `cargo build --release` on Windows builds the program.

## Terms

The source is public so it can be read and checked. Running the published releases is free. Other
uses need permission first: see [LICENSE](LICENSE), and open an issue to ask.

Not affiliated with Cloud Imperium Games. Star Citizen is their trademark.
