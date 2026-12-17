import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


SMOKE = Path(__file__).with_name("provider_smoke.py")


class ProviderSmokeTests(unittest.TestCase):
    def run_smoke(self, *args, reply=b'{"text":"private reply"}\n'):
        return subprocess.run(
            [sys.executable, "-I", str(SMOKE), *args],
            input=reply,
            capture_output=True,
            timeout=5,
            check=False,
        )

    def assert_one_request(self, stdout):
        self.assertTrue(stdout.endswith(b"\n"))
        (frame,) = stdout.splitlines()
        self.assertEqual(json.loads(frame), {
            "model": "staging-model",
            "input": "Reply with OK.",
            "max_output_tokens": 32,
        })

    def test_requires_exact_opt_in_and_model(self):
        for args in ((), ("staging-model",), ("--allow-paid-request",),
                     ("--allow-paid-request", "staging-model", "custom prompt")):
            with self.subTest(args=args):
                result = self.run_smoke(*args)
                self.assertEqual(result.returncode, 2)
                self.assertEqual(result.stdout, b"")
                self.assertEqual(result.stderr, b"Smoke skipped. Expected --allow-paid-request MODEL.\n")

    def test_rejects_regular_file_stdout(self):
        with tempfile.TemporaryFile() as output:
            result = subprocess.run(
                [sys.executable, "-I", str(SMOKE), "--allow-paid-request", "staging-model"],
                input=b'{"text":"unused"}\n',
                stdout=output,
                stderr=subprocess.PIPE,
                timeout=5,
                check=False,
            )
            self.assertEqual(result.returncode, 2)
            self.assertEqual(output.tell(), 0)
            self.assertEqual(result.stderr, b"Smoke requires inherited stdin and stdout pipes.\n")

    def test_emits_only_the_request_and_safe_success_status(self):
        result = self.run_smoke("--allow-paid-request", "staging-model")
        self.assertEqual(result.returncode, 0)
        self.assert_one_request(result.stdout)
        self.assertEqual(result.stderr, b"Smoke passed.\n")

    def test_failure_does_not_retry_or_print_reply(self):
        cases = (
            (b'{"error":"provider_error"}\n{"text":"unused"}\n', b"provider_error"),
            (b'{"error":"private provider detail"}\n', b"protocol_error"),
            (b"", b"protocol_error"),
        )
        for reply, code in cases:
            with self.subTest(code=code):
                result = self.run_smoke("--allow-paid-request", "staging-model", reply=reply)
                self.assertEqual(result.returncode, 1)
                self.assert_one_request(result.stdout)
                self.assertEqual(result.stderr, b"Smoke failed (" + code + b").\n")


if __name__ == "__main__":
    unittest.main()
