import io
import json
from pathlib import Path
import unittest

from sotto_broker import Broker, BrokerError


class InstalledConsumer(unittest.TestCase):
    def test_protocol(self):
        fixture = json.loads(Path(__file__).with_name("protocol.json").read_text(encoding="utf-8"))
        exchanges = fixture["exchanges"]
        self.assertIsInstance(exchanges, list)
        self.assertTrue(exchanges, "Missing fixture exchanges")
        replies = io.BytesIO("".join(item["reply"] for item in exchanges).encode("utf-8"))
        requests = io.BytesIO()
        broker = Broker(replies, requests, fixture["model"])

        for item in exchanges:
            request = item["request"]
            args = request["input"], request["max_output_tokens"]
            if "error" in item:
                with self.assertRaises(BrokerError) as caught:
                    broker.generate(*args)
                self.assertEqual(caught.exception.code, item["error"])
            else:
                self.assertEqual(broker.generate(*args), item["text"])

        self.assertTrue(requests.getvalue().endswith(b"\n"))
        self.assertEqual(
            [json.loads(line) for line in requests.getvalue().split(b"\n")[:-1]],
            [item["request"] for item in exchanges],
        )


if __name__ == "__main__":
    unittest.main()
