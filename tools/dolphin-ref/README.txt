dolphin_ref.sh - reference frame from the real game (Slippi playback Dolphin)
==========================================================================

Dev-only tool (plan step 6.6/6.7): compare the 3D view with the real game at the same replay frame.
Never commit its output images: they are rendered from the game.
The run folder, Dolphin user dir and lock live next to the script and are git-ignored.

Usage
  tools/dolphin-ref/dolphin_ref.sh <replay.slp> <frame> <out.png>

  <frame> is a Slippi frame index (-123 = first frame, 0 = "GO"). Valid range: -122 .. last frame.
  Writes a 640x480 PNG (4:3, the game's camera, HUD included). Exit 0 on success; non-zero with a
  "dolphin_ref: error: ..." line on stderr on any failure. Warnings also go to stderr.

  Example:
    tools/dolphin-ref/dolphin_ref.sh test/fixtures/ko-fd-puff-falcon-v3.20.slp 900 /tmp/ref/f900.png

  Options (environment):
    REF_RAW=1          keep Dolphin's native dump size, 584x480 (not aspect-corrected)
    REF_TIMEOUT=120    seconds Dolphin may take to reach the frame
    REF_LOCK_WAIT=900  seconds to wait for another run to finish
    REF_KEEP=1         keep the run folder (comm.json, dump/ref.avi, kwin.log, status.json) for debugging
    REF_DOLPHIN, REF_ISO  override the playback AppImage / Melee ISO paths
    REF_X_DISPLAY=:97  run Dolphin on this X display (e.g. a running Xvfb) instead of the nested
                       KWin. Use it when the compositor fails: in December 2026 its Xwayland stopped
                       with "wl_drm@12: error 1: invalid format" on the dev machine.
    REF_SPAN=8         frames to play past <frame>. With REF_KEEP=1, every frame of the range is in
                       the run folder's dump/ref.avi: dump frame k = replay frame <frame> + k, e.g.
                       ffmpeg -i dump/ref.avi -start_number 0 out/%d.png (file k = frame <frame>+k).
                       Raise REF_TIMEOUT for long spans.

How it works
  Reads the replay's last frame (lastframe.py), writes a comm file asking playback Dolphin for
  startFrame = frame-1 .. endFrame = frame+8, and runs Dolphin (isolated user dir ./userdir, frame dump
  on as lossless FFV1 AVI, no audio) inside a private nested compositor:
  dbus-run-session -- kwin_wayland --virtual --xwayland. driver.py reads Dolphin's --cout
  [CURRENT_FRAME] lines, sends SIGINT to Dolphin's process group once the end frame is reached, and
  waits for it to exit. Then ffmpeg extracts dump frame k = frame - startFrame - 1
  (R1's measured mapping: dump frame k = replay frame startFrame + 1 + k) and scales it to 640x480.
  Every process is killed by PID / process group; nothing is killed by name.

Checked
  - ko-fd-puff-falcon-v3.20.slp at 131, 300, 692, 693, 900, 5836, 5840.
  - Frame exactness: P2's damage goes 0 -> 12% at frame 693 in the replay data; the 692 image shows
    0%, the 693 image 12%. The game timer matches 8:00 - frame/60 (300 -> 7:54.99, 692 -> 7:48.46,
    5836 -> 6:22.73) and steps by one frame between neighbours.

Speed
  About 7 s per call for early/mid-game frames (13 s on a cold first run), plus ~1 s per 1,200 frames
  of seek (frame 5836: 12 s). Dolphin boots and fast-forwards to the frame, then plays ~10 frames in
  real time.

Limits
  - ONE run at a time: a flock on ./.lock serializes calls (the Dolphin user dir is shared). Several
    agents can call it in parallel; they just queue (each waits up to REF_LOCK_WAIT s). For many
    frames, it is still one Dolphin boot per frame (no batch mode).
  - Frame -123 can't be captured (the dump starts one frame after startFrame); use -122.
  - The last ~3 frames of a game are never dumped by Dolphin: asking for them returns the last dumped
    frame (warning on stderr says which).
  - Image is the native 584x480 render scaled to 640x480 (1x internal resolution, no higher-res option
    yet). Same camera, HUD and timer as Slippi playback; no seekbar or on-screen FPS.
  - Needs: the playback AppImage (~/.config/Slippi Launcher/playback/) and the NTSC 1.02 ISO (REF_ISO, default ~/Downloads/Super Smash Bros. Melee (USA) (En,Ja) (v1.02).iso), python3, ffmpeg/ffprobe, flock,
    kwin_wayland, dbus-run-session. Linux/KDE only.
  - Not tested: replays with lag frames, non-standard stages/mods, replays still being written.
