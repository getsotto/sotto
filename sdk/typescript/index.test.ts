import assert from 'node:assert/strict';
import test from 'node:test';
import { Broker, BrokerError } from './index.ts';

const encoder = new TextEncoder();
const privateDetail = 'private detail';

function fixture(...replies: (string | Uint8Array | null)[][]) {
  const requests: string[] = [];
  let controller: ReadableStreamDefaultController<Uint8Array>;
  const reader = new ReadableStream<Uint8Array>({ start(value) { controller = value; } });
  const writer = new WritableStream<Uint8Array>({
    write(frame) {
      requests.push(new TextDecoder().decode(frame));
      for (const chunk of replies.shift() ?? []) {
        if (chunk === null) {
          controller.close();
        } else {
          controller.enqueue(typeof chunk === 'string' ? encoder.encode(chunk) : chunk);
        }
      }
    },
  });
  return { reader, writer, requests, broker: new Broker(reader, writer, 'model-1.0_test') };
}

function safeCode(code: string) {
  return (error: unknown) => {
    assert.ok(error instanceof BrokerError);
    assert.equal(error.code, code);
    assert.equal(error.message, code);
    assert.equal(error.cause, undefined);
    return true;
  };
}

test('reads fragmented UTF-8 and supports repeated calls', async () => {
  const data = encoder.encode('{"text":"é"}\n');
  const { broker, requests } = fixture([data.slice(0, 10), data.slice(10)], ['{"text":""}\n']);
  assert.equal(await broker.generate('olá', 32768), 'é');
  assert.equal(await broker.generate('next', 1), '');
  assert.deepEqual(requests, [
    '{"model":"model-1.0_test","input":"olá","max_output_tokens":32768}\n',
    '{"model":"model-1.0_test","input":"next","max_output_tokens":1}\n',
  ]);
});

test('rejects concurrent calls and keeps valid broker errors recoverable', async () => {
  const { broker, requests } = fixture(['{"error":"denied"}\n'], ['{"text":"ok"}\n']);
  const denied = assert.rejects(broker.generate(privateDetail, 1), safeCode('denied'));
  await assert.rejects(broker.generate('concurrent', 1), safeCode('busy'));
  await denied;
  assert.equal(await broker.generate('next', 1), 'ok');
  assert.equal(requests.length, 2);
});

test('validates input, model, token count and encoded request frame', async () => {
  const { broker, reader, writer, requests } = fixture(['{"text":"ok"}\n']);
  for (const model of ['', 'a\n', 'x'.repeat(129), 'a/b']) {
    assert.throws(() => new Broker(reader, writer, model), safeCode('invalid_request'));
  }
  for (const [input, tokens] of [
    ['', 1], ['é'.repeat(8193), 1], ['\uD800', 1], ['\0'.repeat(16384), 1],
    ['ok', 0], ['ok', 32769], ['ok', 1.5], ['ok', NaN],
  ] as const) {
    await assert.rejects(broker.generate(input, tokens), safeCode('invalid_request'));
  }
  assert.equal(requests.length, 0);
  assert.equal(await broker.generate('é'.repeat(8192), 1), 'ok');
});

test('accepts a reply of exactly 2 MiB including the newline', async () => {
  const payload = 'a'.repeat(2 * 1024 * 1024 - '{"text":""}\n'.length);
  const { broker } = fixture([`{"text":"${payload}"}\n`]);
  assert.equal((await broker.generate('hello', 1)).length, payload.length);
});

test('fails closed on malformed, oversized, truncated or surplus replies', async () => {
  for (const chunks of [
    ['{"error":"private detail"}\n'],
    ['{"text":"private detail","extra":0}\n'],
    ['{"text":"private detail","text":"ok"}\n'],
    ['{"text":"ok"}\n{"text":"surplus"}\n'],
    ['{"text":"private detail"}', null],
    [new Uint8Array([0xff, 10])],
    ['{"text":"', new Uint8Array(2 * 1024 * 1024), '"}\n'],
  ]) {
    const { broker, requests } = fixture(chunks, ['{"text":"ok"}\n']);
    await assert.rejects(broker.generate('first', 1), safeCode('protocol_error'));
    await assert.rejects(broker.generate('second', 1), safeCode('protocol_error'));
    assert.equal(requests.length, 1);
  }
});

test('fails closed on transport rejection without exposing its error', async () => {
  let writes = 0;
  const broker = new Broker(new ReadableStream<Uint8Array>(), new WritableStream<Uint8Array>({
    write() {
      writes++;
      throw new Error(privateDetail);
    },
  }), 'model');
  await assert.rejects(broker.generate('first', 1), safeCode('transport_error'));
  await assert.rejects(broker.generate('second', 1), safeCode('transport_error'));
  assert.equal(writes, 1);
});

test('rejects unpaired surrogates in text replies and accepts valid pairs', async () => {
  for (const escape of ['\\ud800', '\\udfff']) {
    const { broker, requests } = fixture([`{"text":"${escape}"}\n`]);
    await assert.rejects(broker.generate('first', 1), safeCode('protocol_error'));
    await assert.rejects(broker.generate('second', 1), safeCode('protocol_error'));
    assert.equal(requests.length, 1);
  }
  const { broker } = fixture(['{"text":"\\ud83d\\ude00"}\n']);
  assert.equal(await broker.generate('first', 1), '😀');
});

test('rejects close while busy and releases both locks without closing the host streams', async () => {
  const { broker, reader, writer } = fixture(['{"text":"done"}\n'], ['{"text":"host"}\n']);
  const pending = broker.generate('first', 1);
  assert.throws(() => broker.close(), safeCode('busy'));
  assert.equal(reader.locked, true);
  assert.equal(writer.locked, true);
  assert.equal(await pending, 'done');

  broker.close();
  broker.close();
  assert.equal(reader.locked, false);
  assert.equal(writer.locked, false);
  await assert.rejects(broker.generate('after close', 1), safeCode('transport_error'));

  const hostReader = reader.getReader();
  const hostWriter = writer.getWriter();
  await hostWriter.write(encoder.encode('host request\n'));
  assert.deepEqual(await hostReader.read(), {
    value: encoder.encode('{"text":"host"}\n'),
    done: false,
  });
  hostReader.releaseLock();
  hostWriter.releaseLock();
});
