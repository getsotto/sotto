"""Serve one synthetic machine environment on loopback for the action companions CI job.

Usage: python3 -I service.py <outputs> <statuses>

Appends server, token and rejected-token lines to <outputs> once it is listening, and the status of
each response to <statuses>. The environment holds a single secret named PRESENT. Every value here
is made up, so the job needs no credentials and is safe on pull requests from forks.

snapshot.json comes from the fixture helpers in crates/cli/tests/machine_check_cli.rs. To replace
it, print fixture(&[row("PRESENT")]).snapshot() without the grant's expiry fields, so it never goes
stale, and keep MACHINE_SECRET unchanged so the key below still opens it.
"""

import sys
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

API_TOKEN = "smt_api-canary"
MACHINE_KEY = "MT1-89144-GJ289-144GJ-28914-4GJ28-9144G-J2891-44GJ2-89144-GJ289-1EN3G"


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path != "/machine/secrets":
            status, body = 404, b"{}"
        elif self.headers.get("Authorization") != f"Bearer {API_TOKEN}":
            status, body = 401, b"{}"
        else:
            status, body = 200, self.server.snapshot
        with self.server.statuses.open("a", encoding="utf-8") as log:
            log.write(f"{status}\n")
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, _format, *args):
        pass


def main(outputs, statuses):
    with HTTPServer(("127.0.0.1", 0), Handler) as server:
        server.snapshot = Path(__file__).with_name("snapshot.json").read_bytes()
        server.statuses = Path(statuses)
        with Path(outputs).open("a", encoding="utf-8") as stream:
            stream.write(
                f"server=http://127.0.0.1:{server.server_port}\n"
                f"token={API_TOKEN}.{MACHINE_KEY}\n"
                f"rejected-token=smt_rejected-canary.{MACHINE_KEY}\n"
            )
        server.serve_forever()


if __name__ == "__main__":
    main(*sys.argv[1:])
