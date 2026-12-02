"""Private WSL loopback endpoint for one Windows-hosted MCP connection."""
import hmac
import http.server
import json
import os
import queue
import sys
import threading
import uuid

MAX_BODY = 8 * 1024 * 1024
token = sys.stdin.buffer.readline(256).strip().decode("ascii")
if not token:
    sys.exit(1)
pending = {}
lock = threading.Lock()
output = threading.Lock()


class LocalServer(http.server.ThreadingHTTPServer):
    slots = threading.BoundedSemaphore(16)
    def process_request(self, request, address):
        if not self.slots.acquire(blocking=False):
            self.shutdown_request(request)
            return
        super().process_request(request, address)

    def process_request_thread(self, request, address):
        try:
            super().process_request_thread(request, address)
        finally:
            self.slots.release()


class Relay(http.server.BaseHTTPRequestHandler):
    timeout = 15
    def log_message(self, *args):
        pass

    def do_POST(self):
        if self.path != "/mcp" or "Origin" in self.headers or not hmac.compare_digest(
            self.headers.get("Authorization", ""), "Bearer " + token
        ):
            self.send_error(403)
            return
        try:
            size = int(self.headers["Content-Length"])
            if not 0 < size <= MAX_BODY:
                raise ValueError()
            message = json.loads(self.rfile.read(size))
        except (ValueError, TypeError):
            self.send_error(400)
            return
        key = uuid.uuid4().hex
        answer = queue.Queue(maxsize=1)
        with lock:
            pending[key] = answer
        try:
            with output:
                print(json.dumps({"id": key, "message": message}, separators=(",", ":")), flush=True)
            response = answer.get()
            body = json.dumps(response["body"], separators=(",", ":")).encode() if response["body"] is not None else b""
            self.send_response(response["status"])
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        finally:
            with lock:
                pending.pop(key, None)


def replies():
    try:
        for line in sys.stdin.buffer:
            response = json.loads(line)
            with lock:
                target = pending.get(response["id"])
            if target is not None:
                target.put(response)
    finally:
        # Windows closes this private pipe on cancellation, crash, or session end.
        os._exit(0)


with LocalServer(("127.0.0.1", 0), Relay) as server:
    print(server.server_port, flush=True)
    threading.Thread(target=replies, daemon=True).start()
    server.serve_forever()
