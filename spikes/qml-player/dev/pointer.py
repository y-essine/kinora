"""A mouse for a headless compositor: a virtual pointer (wlr-virtual-pointer)
that stays plugged in and does what its standard input says, one line each:

    move X Y        to this point of the output (WIDTH and HEIGHT are argv[1:3])
    click           the left button, down and up
    scroll CLICKS   the wheel, down for a positive count

It speaks the Wayland wire protocol itself, so it needs nothing installed.
"""
import os, socket, struct, sys, time

WIDTH, HEIGHT = int(sys.argv[1]), int(sys.argv[2])
sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
sock.connect(os.path.join(os.environ["XDG_RUNTIME_DIR"], os.environ["WAYLAND_DISPLAY"]))


def send(obj, opcode, payload=b""):
    sock.sendall(struct.pack("<IHH", obj, opcode, 8 + len(payload)) + payload)


def text(value):
    raw = value.encode() + b"\0"
    return struct.pack("<I", len(raw)) + raw + b"\0" * (-len(raw) % 4)


def events(until):
    """Reads events until `until(obj, opcode, body)` says stop."""
    buffer = b""
    while True:
        while len(buffer) < 8:
            buffer += sock.recv(4096)
        obj, opcode, size = struct.unpack("<IHH", buffer[:8])
        while len(buffer) < size:
            buffer += sock.recv(4096)
        body, buffer = buffer[8:size], buffer[size:]
        if until(obj, opcode, body):
            return


REGISTRY, DONE, MANAGER, POINTER = 2, 3, 4, 5
found = {}


def on_global(obj, opcode, body):
    if obj == REGISTRY and opcode == 0:
        name, length = struct.unpack("<II", body[:8])
        found[body[8:8 + length - 1].decode()] = (name, struct.unpack("<I", body[8 + length + (-length % 4):][:4])[0])
    return obj == DONE


send(1, 1, struct.pack("<I", REGISTRY))  # wl_display.get_registry
send(1, 0, struct.pack("<I", DONE))  # wl_display.sync
events(on_global)
name, version = found["zwlr_virtual_pointer_manager_v1"]
send(REGISTRY, 0, struct.pack("<I", name) + text("zwlr_virtual_pointer_manager_v1") + struct.pack("<II", 1, MANAGER))
send(MANAGER, 0, struct.pack("<II", 0, POINTER))  # create_virtual_pointer(no seat)

now = lambda: int(time.monotonic() * 1000) & 0xFFFFFFFF
frame = lambda: send(POINTER, 4)
for line in sys.stdin:
    words = line.split()
    if not words:
        continue
    if words[0] == "move":
        send(POINTER, 1, struct.pack("<IIIII", now(), int(words[1]), int(words[2]), WIDTH, HEIGHT))
        frame()
    elif words[0] == "click":
        for state in (1, 0):
            send(POINTER, 2, struct.pack("<III", now(), 0x110, state))
            frame()
            time.sleep(0.06)
    elif words[0] == "scroll":
        clicks = int(words[1])
        for _ in range(abs(clicks)):
            step = 15 if clicks > 0 else -15
            send(POINTER, 5, struct.pack("<I", 0))  # axis_source: wheel
            send(POINTER, 7, struct.pack("<IIii", now(), 0, step * 256, 1 if clicks > 0 else -1))
            frame()
            time.sleep(0.03)
