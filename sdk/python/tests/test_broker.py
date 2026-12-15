import io
import json
import unittest

from sotto_broker import Broker, BrokerError


class FragmentedReader(io.BytesIO):
    def readline(self, size=-1):
        return super().readline(min(size, 3))


class ShortWriter(io.BytesIO):
    def write(self, data):
        return super().write(data[:4])


class BrokenWriter(io.BytesIO):
    def flush(self):
        raise OSError("private host detail")


class BrokerTests(unittest.TestCase):
    def assert_code(self, code, call, *args):
        with self.assertRaises(BrokerError) as caught:
            call(*args)
        self.assertEqual(caught.exception.code, code)
        self.assertEqual(str(caught.exception), code)
        self.assertIsNone(caught.exception.__context__)

    def test_fragmented_success_and_repeated_calls(self):
        reader = FragmentedReader('{"text":"Olá"}\n{"text":""}\n'.encode())
        writer = ShortWriter()
        broker = Broker(reader, writer, "model-1")
        self.assertEqual(broker.generate("café\n", 32768), "Olá")
        self.assertEqual(broker.generate("next", 1), "")
        self.assertEqual(
            [json.loads(line) for line in writer.getvalue().splitlines()],
            [
                {"model": "model-1", "input": "café\n", "max_output_tokens": 32768},
                {"model": "model-1", "input": "next", "max_output_tokens": 1},
            ],
        )

    def test_known_rejections_keep_session_usable(self):
        codes = ("invalid_request", "denied", "unavailable", "provider_error")
        replies = b"".join(json.dumps({"error": code}).encode() + b"\n" for code in codes)
        broker = Broker(io.BytesIO(replies + b'{"text":"ok"}\n'), io.BytesIO(), "m")
        for code in codes:
            self.assert_code(code, broker.generate, "private prompt", 1)
        self.assertEqual(broker.generate("next", 1), "ok")

    def test_invalid_requests_do_not_touch_pipes(self):
        writer = io.BytesIO()
        reader = io.BytesIO(b'{"text":"ok"}\n')
        broker = Broker(reader, writer, "m")
        for model in ("", "m\n", "é", "x" * 129, None):
            self.assert_code("invalid_request", Broker, reader, writer, model)
        for prompt, tokens in (
            ("", 1), ("é" * 8193, 1), ("\ud800", 1), ("\0" * 16384, 1),
            (b"x", 1), ("x", 0), ("x", 32769), ("x", True), ("x", 1.0),
        ):
            self.assert_code("invalid_request", broker.generate, prompt, tokens)
        self.assertEqual(writer.getvalue(), b"")
        self.assertEqual(reader.tell(), 0)
        self.assertEqual(broker.generate("é" * 8192, 1), "ok")

    def test_malformed_replies_close_session_without_echo(self):
        for frame in (
            b'{"error":"private host detail"}\n',
            b'{"error":"busy"}\n',
            b'{"text":"a","text":"b"}\n',
            b'{"text":"a","extra":0}\n',
            b'{"text":true}\n',
            b'{"text":"\\ud800"}\n',
            b'{"text":"\xff"}\n',
            b'{"text":"unfinished"}',
            b"",
        ):
            with self.subTest(frame=frame):
                self.assert_closed(frame)

    def test_reply_size_includes_newline(self):
        limit = 2 * 1024 * 1024
        frame = b'{"text":"' + b"x" * (limit - 12) + b'"}\n'
        broker = Broker(io.BytesIO(frame), io.BytesIO(), "m")
        self.assertEqual(len(broker.generate("x", 1)), limit - 12)
        self.assert_closed(frame[:-1] + b" \n" + b'{"text":"unread"}\n')

    def assert_closed(self, replies):
        reader = io.BytesIO(replies)
        writer = io.BytesIO()
        broker = Broker(reader, writer, "m")
        self.assert_code("protocol_error", broker.generate, "x", 1)
        positions = reader.tell(), writer.tell()
        self.assert_code("protocol_error", broker.generate, "next", 1)
        self.assertEqual((reader.tell(), writer.tell()), positions)

    def test_transport_failure_closes_session(self):
        writer = BrokenWriter()
        broker = Broker(io.BytesIO(), writer, "m")
        self.assert_code("transport_error", broker.generate, "x", 1)
        position = writer.tell()
        self.assert_code("transport_error", broker.generate, "next", 1)
        self.assertEqual(writer.tell(), position)

    def test_overlapping_call_is_rejected(self):
        class ReentrantWriter(io.BytesIO):
            def flush(inner_self):
                self.assert_code("busy", broker.generate, "overlap", 1)

        writer = ReentrantWriter()
        broker = Broker(io.BytesIO(b'{"text":"ok"}\n'), writer, "m")
        self.assertEqual(broker.generate("original", 1), "ok")
        self.assertEqual(len(writer.getvalue().splitlines()), 1)
