"""Exercise the release binary against its normal HTTPS endpoint in isolated Docker."""

import base64
import csv
import http.server
import io
import json
import pathlib
import socket
import ssl
import subprocess
import tempfile
import threading
import unittest

HOST = "api.track.toggl.com"
TOKEN = "fixture-token"
ROOT = pathlib.Path(__file__).parent


class MockAPI(http.server.ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self):
        super().__init__(("127.0.0.1", 443), Handler)
        self.tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        self.tls.load_cert_chain(ROOT / "cert.pem", ROOT / "key.pem")
        self.handshakes = 0
        self.requests = 0
        self.unauthorized = 0
        self.errors = []

    def get_request(self):
        connection, peer = super().get_request()
        self.handshakes += 1
        try:
            return self.tls.wrap_socket(connection, server_side=True), peer
        except OSError:
            connection.close()
            raise


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        self.server.requests += 1
        auth = "Basic " + base64.b64encode(f"{TOKEN}:api_token".encode()).decode()
        if self.headers.get("Authorization") != auth:
            self.server.unauthorized += 1
            self.send_error(401)
            return
        routes = {
            "/api/v9/workspaces/123/clients": [{"id": 2, "name": "Example Client"}],
            "/api/v9/workspaces/123/projects": [{"id": 7, "name": "Example Project", "active": True}],
            "/api/v9/me/time_entries?end_date=2026-11-01T15%3A00%3A00Z&meta=true&start_date=2026-10-30T15%3A00%3A00Z": [
                {"id": 1, "project_id": 7, "start": "2026-10-31T12:00:00Z", "duration": 1800},
                {"id": 2, "project_id": 7, "start": "2026-10-31T15:00:00Z", "duration": 3600},
            ],
        }
        if self.path not in routes:
            self.server.errors.append(self.path)
            self.send_error(404)
            return
        body = json.dumps(routes[self.path]).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


class CliTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if socket.gethostbyname(HOST) != "127.0.0.1":
            raise RuntimeError(f"run make test-e2e to map {HOST} to loopback")
        cls.api = MockAPI()
        cls.worker = threading.Thread(target=cls.api.serve_forever, daemon=True)
        cls.worker.start()

    @classmethod
    def tearDownClass(cls):
        cls.api.shutdown()
        cls.worker.join()
        cls.api.server_close()
        if cls.api.errors:
            raise AssertionError(f"unexpected API requests: {cls.api.errors}")

    def invoke(self, args, token=TOKEN, trust=True, exit_code=0):
        with tempfile.TemporaryDirectory() as home:
            config = pathlib.Path(home) / ".config/toggl-cli/config.toml"
            config.parent.mkdir(parents=True)
            config.write_text(f'workspace = "123"\ntoken = "{token}"\ntimezone = "Asia/Tokyo"\n')
            # Use the container's normal CA roots for the negative test. An
            # empty trust store can fail before the TLS handshake starts.
            env = {"HOME": home}
            if trust:
                env.update(SSL_CERT_FILE=str(ROOT / "cert.pem"), SSL_CERT_DIR=home)
            result = subprocess.run(
                [ROOT / "toggl", *args],
                env=env,
                capture_output=True, text=True, timeout=10,
            )
        self.assertEqual(result.returncode, exit_code, result.stderr)
        if exit_code:
            self.assertEqual(result.stdout, "")
            self.assertTrue(result.stderr.strip())
        else:
            self.assertEqual(result.stderr, "")
        return result.stdout

    def test_client_list(self):
        actual = self.invoke(["client", "list", "--format", "json"])
        self.assertEqual(json.loads(actual), [{"id": 2, "name": "Example Client"}])

    def test_summary_across_month_boundary(self):
        actual = self.invoke(["summary", "2026-10-31", "2026-11-01", "--format", "csv"])
        self.assertEqual(list(csv.reader(io.StringIO(actual))), [
            ["Project", "2026-10-31", "2026-11-01"],
            ["Example Project", "30", "60"],
        ])

    def test_unauthorized(self):
        before = self.api.unauthorized
        self.invoke(["client", "list", "--format", "json"], token="rejected-token", exit_code=1)
        self.assertEqual(self.api.unauthorized, before + 1)

    def test_reject_untrusted_certificate(self):
        handshakes, requests = self.api.handshakes, self.api.requests
        self.invoke(["client", "list", "--format", "json"], trust=False, exit_code=1)
        self.assertGreater(self.api.handshakes, handshakes)
        self.assertEqual(self.api.requests, requests)


if __name__ == "__main__":
    unittest.main(verbosity=2)
