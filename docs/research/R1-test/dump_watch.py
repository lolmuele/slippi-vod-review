# usage: GRACE=<s> python3 dump_watch.py <end frame> <log file> <dolphin> [dolphin args...]
# Runs playback Dolphin, stops it cleanly (SIGINT) once [CURRENT_FRAME] reaches end, logs timing.
import subprocess, sys, os, signal, time, json
end = int(sys.argv[1]); log = open(sys.argv[2], 'w'); args = sys.argv[3:]
t0 = time.time(); first = None; frames = []
p = subprocess.Popen(args, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True)
for raw in p.stdout:
    line = raw.decode('latin-1').strip('\x00\r\n ')
    if line.startswith('[CURRENT_FRAME]'):
        f = int(line.split()[1]); frames.append(f)
        if first is None: first = time.time()
        if f >= end:
            time.sleep(float(os.environ.get("GRACE") or 0)); stop = time.time(); os.killpg(p.pid, signal.SIGINT); break
    elif line.startswith('['):
        log.write(f'{time.time()-t0:7.2f} {line}\n')
try: p.wait(30)
except subprocess.TimeoutExpired: os.killpg(p.pid, signal.SIGKILL); log.write('had to SIGKILL\n')
dup = len(frames) - len(set(frames)); gaps = [b for a, b in zip(frames, frames[1:]) if b != a + 1]
log.write(json.dumps({"boot_to_first_frame_s": round(first - t0, 2) if first else None,
    "first_to_end_s": round(stop - first, 2) if first else None, "frames_seen": len(frames),
    "first": frames[:1], "last": frames[-1:], "repeats": dup, "non_consecutive": gaps[:20],
    "exit_after_sigint_s": round(time.time() - stop, 2), "returncode": p.returncode}) + '\n')
