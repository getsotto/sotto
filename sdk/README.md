# Sotto broker clients

These source packages speak the [local broker protocol](../MODEL-BROKER.md). A trusted
launcher starts `sotto broker serve --grant <id>` on the host. It passes only the reply
reader and request writer to the sandbox. Never give the sandbox access to the host
keychain, Sotto data directory or launcher. Both clients use the same interface with a
root grant or a narrower delegated grant.

## Python

Use Python 3.10 or later. Run `python3 -m pip install ./sdk/python` from the checkout
when preparing the sandbox. Supply blocking binary streams in reply, request order.

```python
from sotto_broker import Broker, BrokerError

def evaluate(replies, requests):
    model = Broker(replies, requests, "gpt-4.1-mini")
    try:
        return model.generate("Name the capital of Portugal.", max_output_tokens=128)
    except BrokerError as error:
        if error.code == "denied":
            return None
        raise
```

The caller closes the streams. Run blocking calls outside the event loop in async applications.

## TypeScript

Build from source with `web/node_modules/.bin/tsc -p sdk/typescript` after running
`npm ci` in `web`. Install the built directory as a local package in your application.
Supply Web Streams of bytes. The SDK has no runtime dependencies.

```ts
import { Broker } from '@sotto/broker';

async function evaluate(replies: ReadableStream<Uint8Array>, requests: WritableStream<Uint8Array>) {
  const model = new Broker(replies, requests, 'gpt-4.1-mini');
  try {
    return await model.generate('Name the capital of Portugal.', 128);
  } finally {
    model.close();
  }
}
```

Closing an idle client releases the stream locks. A transport or protocol failure can
cancel the reader and abort the writer.

## Handling failures

Use one client per pair of pipes and wait for each result before submitting the next
prompt. A concurrent call fails with `busy`. Both clients expose `BrokerError.code`.
The broker can report `invalid_request`, `denied`, `unavailable` or `provider_error`.
Discard the connection after `protocol_error` or `transport_error`. The clients never
retry automatically. A failed request may already have consumed its allowance.

The launcher owns timeouts and process lifetime. Treat replies as untrusted text.
For remote CI use the separate [HTTPS runner](../WORKLOADS.md#customer-hosted-model-runner).
