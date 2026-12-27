<div align="center">

<img src="assets/icon.png" width="96" alt="">

# Music Camera - DSO

**The camera of Drakensang Online, moving to your music**

<img src="preview.png" alt="The bass with its beats, the song's name and the BPM on top of the game">

[**Download**](download/music-camera-dso.exe) · [Use it](#use-it) · [Internal or external?](#internal-or-external) · [Build it yourself](#build-it-yourself)

</div>

Moves the camera of Drakensang Online in time with the music playing in Spotify, on your own PC. It
can also show the bass, the BPM and the song's name on top of the game, you can choose where.

Changing the running game is most likely against its rules, so **use it at your own risk**: it could
cost you your account. Only you see the camera move.


> This is an unofficial project. It is not affiliated with, endorsed by or sponsored by
> the developers or publishers of Drakensang Online. Use it at your own risk.

## What you need

- Windows 11, or a late version of Windows 10 (64-bit)
- Drakensang Online, the installed 64-bit client
- The Spotify app on the same PC. You don't need to log in to anything here.

## Download it

Get [`music-camera-dso.exe`](download/music-camera-dso.exe) (on its page, click the download button at the
top right) and start it. There is nothing to install and nothing else to download.

Windows may warn that it doesn't know the program, as it isn't signed. **More info**, then **Run
anyway** starts it. If you'd rather not trust a finished program, [build it yourself](#build-it-yourself).

## Use it

1. Enter the game with a character, and play a song in Spotify.
2. Turn on **Move to the music**. The beat is found after a few seconds.
3. If the camera moves too early or too late, use **Set timing by tapping**.
4. Tick the graph, the BPM or the song's name to have them on top of the game, and place each with
   **Move on screen**. **Align** says which side of a text stays in place when the next song's name is
   longer or shorter.
5. Tick **Only while the game is the active window** to hide them in other programs.

Minimising hides the window beside the clock; double-click the icon there to get it back. Turning
**Move to the music** off, or closing the program, puts the camera back as the game had it.

Settings are in `%APPDATA%\MusicCameraDSO`. The environment variable `MUSIC_CAMERA_DATA` names another
folder. To remove everything, delete that folder and the program.

## Internal or external?

**External.** Music Camera is a program of its own. It reads and changes the game's memory from outside,
with Windows' `ReadProcessMemory` and `WriteProcessMemory`.

It does change values inside the running game, but only four of them, all of the camera: distance,
field of view, tilt and turn. What the game had is remembered and put back.

It does not:

- put a DLL or any other code into the game, or hook its functions
- change the game's files, or its program in memory
- touch what the game sends to or gets from its server
- use the internet at all. What Spotify plays is listened to on your PC, and neither saved nor sent.

## If something doesn't work

- **"Start Spotify on this PC and play something":** it has to be the Spotify app, not the website.
- **"The camera wasn't found in this version of the game":** an update changed the game too much.
  `cargo test everything_is_found -- --ignored --nocapture` shows what is missing.
- **"Windows doesn't let Music Camera reach the game":** the game runs as administrator, so start Music
  Camera that way too.
- **"Another program is moving the camera":** only one can at a time. Close the other one.
- **It closed with an error:** what happened is in `error.txt` in the settings folder. Please add it when
  you report the problem.
- **The window looks plain:** it reads the game's artwork from the game on your PC, as that isn't part
  of this project. Start the game once, then Music Camera again.

## Build it yourself

You only need this if you don't want to use the download.

1. Install the **Visual Studio Build Tools** with **Desktop development with C++**, which has the
   linker and the Windows SDK: <https://visualstudio.microsoft.com/visual-cpp-build-tools/>
2. Install **Rust** 1.95 or newer, with its usual choices: <https://rustup.rs>. If you have it
   already, `rustup update` brings it up to date.
3. Open a terminal in this folder and run:

       cargo build --release

The program is then `target\release\music-camera-dso.exe`. It needs nothing else beside it, so you can
move it anywhere. The first build takes a few minutes. Close the program before you build again, or
Windows won't let the file be replaced.

## The code

| File | What is in it |
| --- | --- |
| `music.rs` | Listening to Spotify, finding the beat, and the moves |
| `camera.rs` | The camera's numbers, and writing them |
| `memory.rs`, `scan.rs` | Reading the running game, and finding where things are in each version of it |
| `graph.rs`, `overlay.rs` | Drawing what is on top of the game |
| `align.rs`, `layout.rs` | Placing it |
| `engine.rs` | The tray icon and the windows over the game |
| `settings.rs` | What is saved |
| `ui.rs`, `page.rs`, `theme.rs`, `art.rs`, `gamefont.rs` | The window |

`cargo test` runs the tests. They don't need the game.
