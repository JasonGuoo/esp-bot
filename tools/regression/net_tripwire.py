#!/usr/bin/env python3
"""Tripwire HTTP(S) proxy for offline regressions.

run_all.sh points HTTP_PROXY/HTTPS_PROXY/ALL_PROXY here (loopback is exempt via
NO_PROXY). Every proxied request is a would-be network call. It is logged as
`METHOD host[:port]` (no headers or bodies, so no credentials) and answered 403.
A non-empty log fails the run.
Usage: net_tripwire.py LOG_FILE PORT_FILE
"""
import socketserver
import sys
import threading
from datetime import datetime, timezone

LOG, PORT_FILE = sys.argv[1], sys.argv[2]
lock = threading.Lock()


class Handler(socketserver.StreamRequestHandler):
    def handle(self):
        try:
            line = self.rfile.readline(4096).decode("latin-1").strip()
        except OSError:
            return
        parts = line.split()
        if len(parts) >= 2:
            method, target = parts[0], parts[1]
            if method != "CONNECT" and "://" in target:
                target = target.split("://", 1)[1].split("/", 1)[0]
            target = target.split("@")[-1]  # never log userinfo
            with lock, open(LOG, "a") as log:
                log.write(f"{datetime.now(timezone.utc).isoformat()} {method} {target}\n")
        body = b"offline regression: network access is forbidden\n"
        try:
            self.wfile.write(b"HTTP/1.1 403 Forbidden\r\nContent-Length: %d\r\nConnection: close\r\n\r\n" % len(body) + body)
        except OSError:
            pass


class Server(socketserver.ThreadingTCPServer):
    daemon_threads = True
    allow_reuse_address = True


with Server(("127.0.0.1", 0), Handler) as server:
    with open(PORT_FILE, "w") as f:
        f.write(str(server.server_address[1]))
    server.serve_forever()
