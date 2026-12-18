# Sotto broker clients

These packages speak the [local broker protocol](../MODEL-BROKER.md). A trusted
launcher starts `sotto broker serve --grant <id>` on the host. It passes only the reply
reader and request writer to the sandbox. Never give the sandbox access to the host
keychain, Sotto data directory or launcher. Both clients use the same interface with a
root grant or a narrower delegated grant.

## Python

Use Python 3.10 or later. Install the wheel when preparing the sandbox. Supply blocking binary streams in reply, request order.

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

### LangChain Core

Install the wheel with its optional `[langchain]` extra, for example
`python -m pip install "./sotto_broker-0.2.0-py3-none-any.whl[langchain]"`.
The adapter accepts plain text. Convert a template’s prompt value explicitly.

```python
from langchain_core.prompts import PromptTemplate
from langchain_core.runnables import RunnableLambda
from sotto_broker import Broker
from sotto_broker.langchain import broker_runnable

def evaluate(replies, requests):
    broker = Broker(replies, requests, "gpt-4.1-mini")
    prompt = PromptTemplate.from_template("Name the capital of {country}.")
    text = RunnableLambda(lambda value: value.to_string())
    chain = prompt | text | broker_runnable(broker, max_output_tokens=128)
    return chain.invoke({"country": "Portugal"})
```

Use `await chain.ainvoke(...)` in async code. Keep one call in flight per
broker, including during cancellation. For batches set `max_concurrency` to
one. The runnable propagates `BrokerError` without retrying. Keep external
tracing disabled when prompts and replies must remain private.

## TypeScript

Install the npm tarball in your application. The package exports ESM and TypeScript declarations.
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

### Vercel AI SDK

Install the broker tarball with `ai@6` and `@ai-sdk/provider@3.0.19`.
For strict TypeScript builds add `@types/json-schema` as a development
dependency. The optional adapter accepts a single user text prompt.

```ts
import { generateText } from 'ai';
import { Broker } from '@sotto/broker';
import { brokerModel } from '@sotto/broker/ai-sdk';

async function evaluate(replies: ReadableStream<Uint8Array>, requests: WritableStream<Uint8Array>) {
  const broker = new Broker(replies, requests, 'gpt-4.1-mini');
  try {
    const model = brokerModel(broker, { maxOutputTokens: 128 });
    const result = await generateText({
      model, prompt: 'Name the capital of Portugal.', maxRetries: 0,
    });
    return result.text;
  } finally {
    broker.close();
  }
}
```

A call may lower the configured output limit. The adapter rejects higher
limits, system messages, conversation history, tools, structured output,
streaming and sampling settings. The broker supplies text only, so token
usage is unknown and the finish reason is `other`. Keep retries disabled
and avoid tracing sensitive prompts or responses.

## Handling failures

Use one client per pair of pipes and wait for each result before submitting the next
prompt. A concurrent call fails with `busy`. Both clients expose `BrokerError.code`.
The broker can report `invalid_request`, `denied`, `unavailable` or `provider_error`.
Discard the connection after `protocol_error` or `transport_error`. The clients never
retry automatically. A failed request may already have consumed its allowance.

The launcher owns timeouts and process lifetime. Treat replies as untrusted text.
For remote CI use the separate [HTTPS runner](../WORKLOADS.md#customer-hosted-model-runner).

## Packaging and testing

From the checkout, use Python 3.10 or later and Node.js 22.14.0 or later. Use an
empty output directory for each build.

```sh
packages=$(mktemp -d)
bash sdk/packages.sh build "$packages"
bash sdk/packages.sh test "$packages"
```

The build produces a Python wheel and an npm tarball. The tests install both
archives in isolated consumers and check wire framing, UTF-8, recovery after a
broker rejection and malformed replies against a shared protocol fixture.
They also run the client unit suites and compile a consumer against the
installed TypeScript declarations. CI tests Python 3.10, 3.12 and 3.14 with
Node.js 22.14.0 and 24.

## Versioning and distribution

Both packages share a `MAJOR.MINOR.PATCH` version independent of the CLI.
Update `python/pyproject.toml`, `typescript/package.json` and both version
fields in `typescript/package-lock.json` together. Use a major bump for
incompatible public API changes, a minor bump for compatible features and a
patch bump for compatible fixes.

Push a matching tag such as `sdk-v0.2.0`. After the compatibility matrix passes,
download and extract the `broker-sdk-v0.2.0` artefact from the Broker SDKs
workflow run. GitHub Actions retains it for up to 90 days, subject to repository
retention settings. Distribution uses Actions artefacts exclusively.

```sh
python3 -m pip install ./sotto_broker-0.2.0-py3-none-any.whl
npm install ./sotto-broker-0.2.0.tgz
```

## Optional staging qualification

The [operator checklist](qualification/README.md) covers staging Access checks
and an optional one-request provider smoke using the installed Python client.
The smoke requires explicit opt-in and private binary pipes from a trusted
launcher. Its mock-pipe tests run offline.
