import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { Broker, BrokerError } from '@sotto/broker';

const { model, exchanges } = JSON.parse(readFileSync(new URL('./protocol.json', import.meta.url), 'utf8'));
const encoder = new TextEncoder();
const decoder = new TextDecoder();
let replyController;
let index = 0;
const replies = new ReadableStream({ start(controller) { replyController = controller; } });
const requests = new WritableStream({
  write(frame) {
    const { request, reply } = exchanges[index++];
    const line = decoder.decode(frame);
    assert.ok(line.endsWith('\n'));
    assert.deepEqual(JSON.parse(line.slice(0, -1)), request);
    replyController.enqueue(encoder.encode(reply));
  },
});

const broker = new Broker(replies, requests, model);
for (const item of exchanges) {
  const result = broker.generate(item.request.input, item.request.max_output_tokens);
  if ('error' in item) {
    await assert.rejects(result, error => error instanceof BrokerError && error.code === item.error);
  } else {
    assert.equal(await result, item.text);
  }
}
assert.equal(index, exchanges.length);
