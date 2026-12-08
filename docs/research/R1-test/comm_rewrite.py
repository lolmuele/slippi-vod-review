# usage: python3 comm_rewrite.py <comm.json> <log file> <dolphin> -i <comm.json> -e <iso> --cout ...
# Start playback at 0, after 120 frames rewrite the comm file (new commandId, startFrame 1000),
# log where [CURRENT_FRAME] goes and how long the jump takes.
import subprocess, sys, os, signal, time, json
comm, log, args = sys.argv[1], open(sys.argv[2], 'w'), sys.argv[3:]
replay = json.load(open(comm))['replay']
p = subprocess.Popen(args, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True)
t_rw = None; prev = None
for raw in p.stdout:
    line = raw.decode('latin-1').strip('\x00\r\n ')
    if not line.startswith('['): continue
    if line.startswith('[CURRENT_FRAME]'):
        f = int(line.split()[1])
        if prev is not None and f != prev + 1: log.write(f'{time.time():.2f} jump {prev} -> {f}' + (f' ({time.time()-t_rw:.2f} s after rewrite)' if t_rw else '') + '\n')
        prev = f
        if f == 120 and t_rw is None:
            tmp = comm + '.tmp'
            json.dump({"mode": "normal", "replay": replay, "startFrame": 1000, "endFrame": 1300, "isRealTimeMode": False, "commandId": "r1-rewrite"}, open(tmp, 'w'))
            os.replace(tmp, comm); t_rw = time.time(); log.write(f'{t_rw:.2f} rewrote comm at frame 120\n')
        if f in (0, 500, 999, 1000, 1001, 1060): log.write(f'{time.time():.2f} frame {f}\n')
        if f >= 1060: break
        if t_rw and time.time() - t_rw > 20: log.write('no jump within 20 s\n'); break
    else:
        log.write(f'{time.time():.2f} {line}\n')
os.killpg(p.pid, signal.SIGINT)
try: p.wait(20)
except subprocess.TimeoutExpired: os.killpg(p.pid, signal.SIGKILL)
