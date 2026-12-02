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


def reply(body):
    with output:
        sys.stdout.buffer.write(body + b"\n")
        sys.stdout.buffer.flush()


def request_error(code, message, request_id=None):
    return json.dumps({"jsonrpc": "2.0", "id": request_id, "error": {"code": code, "message": message}}).encode()


def dispatch(line):
    try:
        try:
            request = json.loads(line)
        except (ValueError, RecursionError):
            reply(request_error(-32700, "Invalid MCP JSON"))
            return
        if not isinstance(request, dict):
            reply(request_error(-32600, "Expected an MCP request object"))
            return
        try:
            opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
            message = urllib.request.Request(url, line, {"Authorization": "Bearer " + token, "Content-Type": "application/json"})
            with opener.open(message) as response:
                result = response.read()
        except OSError:
            result = request_error(-32603, "Nexa host connection closed", request.get("id"))
        if "id" in request:
            reply(result)
    finally:
        slots.release()


with concurrent.futures.ThreadPoolExecutor(max_workers=16) as pool:
    while line := sys.stdin.buffer.readline(limit + 1):
        if len(line) > limit and not line.endswith(b"\n"):
            while line and not line.endswith(b"\n"):
                line = sys.stdin.buffer.readline(65536)
            reply(request_error(-32600, "MCP request exceeds the size limit"))
            continue
        slots.acquire()
        pool.submit(dispatch, line.rstrip(b"\n"))
