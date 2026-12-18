"""Send one synthetic qualification request over inherited broker pipes."""

import os
import stat
import sys


def main(args: list[str]) -> int:
    if len(args) != 2 or args[0] != "--allow-paid-request":
        print("Smoke skipped. Expected --allow-paid-request MODEL.", file=sys.stderr)
        return 2

    try:
        if not all(stat.S_ISFIFO(os.fstat(fd).st_mode) for fd in (0, 1)):
            print("Smoke requires inherited stdin and stdout pipes.", file=sys.stderr)
            return 2
        from sotto_broker import Broker, BrokerError
    except (ImportError, OSError):
        print("Smoke setup failed.", file=sys.stderr)
        return 2

    try:
        with os.fdopen(1, "wb", buffering=0, closefd=False) as requests:
            broker = Broker(sys.stdin.buffer, requests, args[1])
            broker.generate("Reply with OK.", max_output_tokens=32)
    except BrokerError as error:
        print(f"Smoke failed ({error.code}).", file=sys.stderr)
        return 1

    print("Smoke passed.", file=sys.stderr)
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
