import assert from 'node:assert/strict';
import { generateText, jsonSchema, Output, streamText, tool } from 'ai';
import { Broker, BrokerError } from '@sotto/broker';
import { brokerModel } from '@sotto/broker/ai-sdk';

const encoder = new TextEncoder();
const decoder = new TextDecoder();
let replyController;
const frames = [];
const replies = new ReadableStream({
  start(controller) { replyController = controller; },
});
const requests = new WritableStream({
  write(frame) {
    frames.push(decoder.decode(frame));
    const reply = frames.length === 2 ? '{"error":"denied"}\n' : '{"text":"Olá"}\n';
    replyController.enqueue(encoder.encode(reply));
  },
});

const broker = new Broker(replies, requests, 'model-1');
const invalid = error => error instanceof BrokerError && error.code === 'invalid_request';
for (const maxOutputTokens of [0, -1, 1.5, 32769, NaN, Infinity, undefined]) {
  assert.throws(() => brokerModel(broker, { maxOutputTokens }), invalid);
}

const model = brokerModel(broker, { maxOutputTokens: 32768 });
const settings = { model, maxRetries: 0 };
const result = await generateText({ ...settings, prompt: 'café\n', maxOutputTokens: 8 });
assert.equal(result.text, 'Olá');
assert.equal(result.finishReason, 'other');
assert.equal(result.usage.inputTokens, undefined);
assert.equal(result.usage.outputTokens, undefined);
assert.equal(result.usage.totalTokens, undefined);
assert.deepEqual(frames, ['{"model":"model-1","input":"café\\n","max_output_tokens":8}\n']);

await assert.rejects(generateText({ ...settings, prompt: 'restricted' }),
  error => error instanceof BrokerError && error.code === 'denied');
assert.deepEqual(frames.slice(1), ['{"model":"model-1","input":"restricted","max_output_tokens":32768}\n']);

const twoParts = [{ type: 'text', text: 'one' }, { type: 'text', text: 'two' }];
for (const unsupported of [
  { prompt: '', maxOutputTokens: 1 },
  { prompt: 'text', maxOutputTokens: 32769 },
  { prompt: 'text', system: 'instruction' },
  { messages: [{ role: 'user', content: 'one' }, { role: 'user', content: 'two' }] },
  { messages: [{ role: 'user', content: twoParts }] },
  { messages: [{ role: 'user', content: [{ type: 'image', image: new Uint8Array([0]) }] }] },
  { prompt: 'text', temperature: 0 },
  { prompt: 'text', stopSequences: ['stop'] },
  { prompt: 'text', abortSignal: new AbortController().signal },
  { prompt: 'text', headers: { 'x-example': 'value' } },
  { prompt: 'text', headers: { 'user-agent': 'custom' } },
  { prompt: 'text', providerOptions: { sotto: { option: true } } },
  { prompt: 'text', output: Output.json() },
  { prompt: 'text', tools: { example: tool({ inputSchema: jsonSchema({ type: 'object' }) }) } },
]) {
  await assert.rejects(generateText({ ...settings, ...unsupported }), invalid);
}
// A rejected attachment must not trigger the framework's default downloader.
const url = new URL('https://fixture.invalid/attachment');
let planned = 0;
for (const part of [
  { type: 'image', image: url },
  { type: 'file', data: url, mediaType: 'application/pdf' },
]) {
  await assert.rejects(generateText({
    ...settings,
    messages: [{ role: 'user', content: [part] }],
    experimental_download: async assets => assets.map(asset => {
      planned += 1;
      assert.equal(asset.isUrlSupportedByModel, true);
      return null;
    }),
  }), invalid);
}
assert.equal(planned, 2);

const errors = [];
const stream = streamText({
  ...settings,
  prompt: 'text',
  onError: ({ error }) => errors.push(error),
});
for await (const part of stream.fullStream) {
  if (part.type === 'error') {
    assert.ok(invalid(part.error));
  }
}
assert.equal(errors.length, 1);
assert.ok(invalid(errors[0]));
assert.equal(frames.length, 2);
broker.close();
