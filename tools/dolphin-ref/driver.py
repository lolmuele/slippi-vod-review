# Runs inside the nested KWin session. Starts playback Dolphin with a frame dump, reads --cout,
# stops Dolphin (SIGINT to its own process group) once [CURRENT_FRAME] reaches the stop frame.
# usage: driver.py <status.json> <pidfile> <stop_frame> <timeout_s> <dolphin> [args...]
import json, os, signal, subprocess, sys, time

status_path, pidfile, stop, timeout = sys.argv[1], sys.argv[2], int(sys.argv[3]), float(sys.argv[4])
args = sys.argv[5:]
t0 = time.time()
st = {"frames": [], "game_end": None, "error": None, "returncode": None}
p = subprocess.Popen(args, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                     stdin=subprocess.DEVNULL, start_new_session=True)
with open(pidfile, "w") as f:
    f.write(str(p.pid))


def on_alarm(*_):
    raise TimeoutError


signal.signal(signal.SIGALRM, on_alarm)
signal.alarm(int(timeout))
try:
    for raw in p.stdout:
        line = raw.decode("latin-1").replace("\x00", "").strip()
        if line.startswith("[GAME_END_FRAME]"):
            st["game_end"] = int(line.split()[1])
            stop = min(stop, st["game_end"])
        elif line.startswith("[CURRENT_FRAME]"):
            n = int(line.split()[1])
            st["frames"].append(n)
            if n >= stop:
                time.sleep(0.3)
                break
    else:
        st["error"] = "Dolphin exited before reaching the frame"
except TimeoutError:
    st["error"] = f"timed out after {timeout:.0f} s (last frame seen: {st['frames'][-1] if st['frames'] else None})"
signal.alarm(0)
try:
    os.killpg(p.pid, signal.SIGINT)
except ProcessLookupError:
    pass
try:
    p.wait(15)
except subprocess.TimeoutExpired:
    os.killpg(p.pid, signal.SIGKILL)
    p.wait(5)
    st["error"] = (st["error"] or "") + " (Dolphin needed SIGKILL; dump may be broken)"
st["returncode"] = p.returncode
# The AppImage runtime can exit before the Dolphin it started: wait for the whole process group to go.
deadline = time.time() + 10
while True:
    try:
        os.killpg(p.pid, 0)
    except ProcessLookupError:
        break
    if time.time() > deadline:
        os.killpg(p.pid, signal.SIGKILL)
        st["warning"] = "leftover Dolphin process needed SIGKILL"
        time.sleep(0.5)
        break
    time.sleep(0.1)
st["seconds"] = round(time.time() - t0, 2)
fr = st["frames"]
st["first_frame"] = fr[0] if fr else None
st["last_frame"] = fr[-1] if fr else None
st["non_consecutive"] = [b for a, b in zip(fr, fr[1:]) if b != a + 1][:10]
del st["frames"]
with open(status_path, "w") as f:
    json.dump(st, f)
