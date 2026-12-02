"""ACP stdio transport over the worker's authenticated loopback endpoint."""
import concurrent.futures
import json
import os
import sys
import threading
import urllib.request

url = "http://127.0.0.1:%d/mcp" % int(os.environ["NEXA_MCP_BRIDGE_PORT"])
token = os.environ["NEXA_MCP_BRIDGE_TOKEN"]
output = threading.Lock()
slots = threading.BoundedSemaphore(16)
limit = 8 * 1024 * 1024


def dispatch(line):
    try:
        request = json.loads(line)
        try:
            opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
            message = urllib.request.Request(url, line, {"Authorization": "Bearer " + token, "Content-Type": "application/json"})
            with opener.open(message) as response:
                result = response.read()
        except OSError:
            result = json.dumps({"jsonrpc": "2.0", "id": request.get("id"), "error": {"code": -32603, "message": "Nexa host connection closed"}}).encode()
        if "id" in request:
            with output:
                sys.stdout.buffer.write(result + b"\n")
                sys.stdout.buffer.flush()
    finally:
        slots.release()


with concurrent.futures.ThreadPoolExecutor(max_workers=16) as pool:
    while line := sys.stdin.buffer.readline(limit + 1):
        if len(line) > limit:
            sys.exit(1)
        slots.acquire()
        pool.submit(dispatch, line)
