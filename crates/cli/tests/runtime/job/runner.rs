pub(super) const RUNNER: &str = r#"import os, subprocess, sys, threading, time
sys.stdin.readline()
# Keep the pipe outside the foreground command's standard streams.
reader, writer = os.pipe()
os.set_inheritable(writer, True)
subprocess.check_call(sys.argv[1:], close_fds=False)

ready = os.environ["HANLIN_TEST_GATE"] + ".ready"
deadline = time.monotonic() + 8
while not os.path.exists(ready) and time.monotonic() < deadline:
    time.sleep(0.01)
assert os.path.exists(ready), "serve did not reach the prompt"
os.close(writer)

result = []
reading = threading.Thread(target=lambda: result.append(os.read(reader, 1)), daemon=True)
reading.start()
reading.join(1.5)
print("pipe EOF" if result == [b''] else "pipe still open")
"#;
