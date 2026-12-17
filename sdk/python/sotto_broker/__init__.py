"""Client for private, host-supplied Sotto broker pipes."""

import json
import re
from threading import Lock
from typing import BinaryIO

__all__ = ["Broker", "BrokerError"]

_MODEL = re.compile(r"[A-Za-z0-9._-]{1,128}")
_REQUEST_LIMIT = 65536
_REPLY_LIMIT = 2 * 1024 * 1024
_REMOTE_ERRORS = frozenset({"invalid_request", "denied", "unavailable", "provider_error"})
_ERROR_CODES = _REMOTE_ERRORS | {"protocol_error", "transport_error", "busy"}


class BrokerError(Exception):
    """A broker failure identified by a safe code."""

    def __init__(self, code: str) -> None:
        self.code = code if type(code) is str and code in _ERROR_CODES else "protocol_error"
        super().__init__(self.code)


def _request(model: str, prompt: str, tokens: int) -> bytes:
    if type(prompt) is str and 0 < len(prompt) <= 16384:
        try:
            input_size = len(prompt.encode("utf-8"))
        except UnicodeError:
            input_size = 0
        if 0 < input_size <= 16384 and type(tokens) is int and 0 < tokens <= 32768:
            frame = json.dumps(
                {"model": model, "input": prompt, "max_output_tokens": tokens},
                ensure_ascii=False,
                separators=(",", ":"),
            ).encode("utf-8") + b"\n"
            if len(frame) <= _REQUEST_LIMIT:
                return frame
    raise BrokerError("invalid_request")


def _unique_object(pairs: list) -> dict:
    obj = dict(pairs)
    if len(obj) != len(pairs):
        raise ValueError
    return obj


def _reply(frame: bytearray) -> tuple[str, str] | None:
    try:
        obj = json.loads(frame.decode("utf-8"), object_pairs_hook=_unique_object)
        if isinstance(obj, dict) and len(obj) == 1:
            field, value = next(iter(obj.items()))
            if isinstance(value, str):
                if field == "text":
                    value.encode("utf-8")
                    return field, value
                if field == "error" and value in _REMOTE_ERRORS:
                    return field, value
    except (ValueError, RecursionError):
        pass
    return None


class Broker:
    """Exchange JSONL frames over blocking binary pipes owned by the caller."""

    def __init__(self, reader: BinaryIO, writer: BinaryIO, model: str) -> None:
        if type(model) is not str or _MODEL.fullmatch(model) is None:
            raise BrokerError("invalid_request")
        self._reader = reader
        self._writer = writer
        self._model = model
        self._lock = Lock()
        self._failure: str | None = None

    def generate(self, input: str, max_output_tokens: int) -> str:
        """Return the broker's text or raise BrokerError."""
        if not self._lock.acquire(blocking=False):
            raise BrokerError("busy")
        try:
            if self._failure is not None:
                raise BrokerError(self._failure)
            frame = _request(self._model, input, max_output_tokens)
            self._failure = "transport_error"
            response = self._exchange(frame)
            if response is None:
                raise BrokerError(self._failure)
            self._failure = "protocol_error"
            reply = _reply(response)
            if reply is None:
                raise BrokerError(self._failure)
            self._failure = None
            field, value = reply
            if field == "error":
                raise BrokerError(value)
            return value
        finally:
            self._lock.release()

    def _exchange(self, frame: bytes) -> bytearray | None:
        try:
            remaining = memoryview(frame)
            while remaining:
                written = self._writer.write(remaining)
                if type(written) is not int or not 0 < written <= len(remaining):
                    return None
                remaining = remaining[written:]
            self._writer.flush()

            response = bytearray()
            while len(response) < _REPLY_LIMIT:
                chunk = self._reader.readline(_REPLY_LIMIT - len(response))
                if not isinstance(chunk, bytes):
                    return None
                response.extend(chunk)
                if chunk.endswith(b"\n") and len(response) <= _REPLY_LIMIT:
                    return response
                if not chunk:
                    break
        except Exception:
            return None
        self._failure = "protocol_error"
        return None
