type ReplyError = 'invalid_request' | 'denied' | 'unavailable' | 'provider_error';
type BrokerErrorCode = ReplyError | 'protocol_error' | 'transport_error' | 'busy';

export class BrokerError extends Error {
  readonly code: BrokerErrorCode;

  constructor(code: BrokerErrorCode) {
    super(code);
    this.name = 'BrokerError';
    this.code = code;
  }
}

const maxReplyBytes = 2 * 1024 * 1024;
const encoder = new TextEncoder();
const unpairedSurrogate = /[\uD800-\uDFFF]/u;
const decoder = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true });

// Check the member count before parsing, since JSON.parse collapses duplicate keys.
const singleStringMember = /^\s*\{\s*"(?:[^"\\]|\\[\s\S])*"\s*:\s*"(?:[^"\\]|\\[\s\S])*"\s*\}\s*$/u;

function isReplyError(value: unknown): value is ReplyError {
  return value === 'invalid_request' || value === 'denied' ||
    value === 'unavailable' || value === 'provider_error';
}

function decodeReply(bytes: Uint8Array): { text: string } | { error: ReplyError } {
  let reply: unknown;
  try {
    const line = decoder.decode(bytes);
    if (singleStringMember.test(line)) {
      reply = JSON.parse(line);
    }
  } catch {
    throw new BrokerError('protocol_error');
  }
  if (typeof reply === 'object' && reply !== null) {
    if ('text' in reply && typeof reply.text === 'string' && !unpairedSurrogate.test(reply.text)) {
      return { text: reply.text };
    }
    if ('error' in reply && isReplyError(reply.error)) {
      return { error: reply.error };
    }
  }
  throw new BrokerError('protocol_error');
}

export class Broker {
  #reader: ReadableStreamDefaultReader<Uint8Array>;
  #writer: WritableStreamDefaultWriter<Uint8Array>;
  #model: string;
  #busy = false;
  #failure?: 'protocol_error' | 'transport_error';
  #replyBuffer?: Uint8Array;

  constructor(reader: ReadableStream<Uint8Array>, writer: WritableStream<Uint8Array>, model: string) {
    if (typeof model !== 'string' || model.length < 1 || model.length > 128 ||
        /[^A-Za-z0-9._-]/u.test(model)) {
      throw new BrokerError('invalid_request');
    }
    this.#model = model;
    try {
      this.#reader = reader.getReader();
      try {
        this.#writer = writer.getWriter();
      } catch {
        this.#reader.releaseLock();
        throw new BrokerError('transport_error');
      }
    } catch {
      throw new BrokerError('transport_error');
    }
  }

  get modelId(): string {
    return this.#model;
  }

  close(): void {
    if (this.#busy) {
      throw new BrokerError('busy');
    }
    if (this.#failure) {
      return;
    }
    this.#failure = 'transport_error';
    this.#replyBuffer = undefined;
    this.#reader.releaseLock();
    this.#writer.releaseLock();
  }

  async generate(input: string, maxOutputTokens: number): Promise<string> {
    if (this.#failure) {
      throw new BrokerError(this.#failure);
    }
    if (this.#busy) {
      throw new BrokerError('busy');
    }
    if (typeof input !== 'string' || input.length < 1 || input.length > 16384 ||
        unpairedSurrogate.test(input) || encoder.encode(input).length > 16384 ||
        !Number.isInteger(maxOutputTokens) || maxOutputTokens < 1 || maxOutputTokens > 32768) {
      throw new BrokerError('invalid_request');
    }
    const frame = encoder.encode(JSON.stringify({
      model: this.#model,
      input,
      max_output_tokens: maxOutputTokens,
    }) + '\n');
    if (frame.length > 65536) {
      throw new BrokerError('invalid_request');
    }

    this.#busy = true;
    let reply: ReturnType<typeof decodeReply>;
    try {
      try {
        await this.#writer.write(frame);
      } catch {
        throw new BrokerError('transport_error');
      }
      reply = decodeReply(await this.#readReply());
    } catch (error) {
      this.#failure = error instanceof BrokerError && error.code === 'protocol_error'
        ? 'protocol_error'
        : 'transport_error';
      this.#replyBuffer = undefined;
      void this.#reader.cancel().catch(() => {});
      void this.#writer.abort().catch(() => {});
      this.#reader.releaseLock();
      this.#writer.releaseLock();
      throw new BrokerError(this.#failure);
    } finally {
      this.#busy = false;
    }

    if ('error' in reply) {
      throw new BrokerError(reply.error);
    }
    return reply.text;
  }

  async #readReply(): Promise<Uint8Array> {
    const buffer = this.#replyBuffer ??= new Uint8Array(maxReplyBytes);
    let length = 0;
    while (true) {
      let result: ReadableStreamReadResult<Uint8Array>;
      try {
        result = await this.#reader.read();
      } catch {
        throw new BrokerError('transport_error');
      }
      if (result.done) {
        throw new BrokerError('protocol_error');
      }
      const chunk = result.value;
      const remaining = maxReplyBytes - length;
      if (chunk.length > remaining) {
        throw new BrokerError('protocol_error');
      }
      const newline = chunk.indexOf(10);
      if (newline !== -1 && newline !== chunk.length - 1) {
        throw new BrokerError('protocol_error');
      }
      const content = newline === -1 ? chunk : chunk.subarray(0, newline);
      buffer.set(content, length);
      length += content.length;
      if (newline !== -1) {
        return buffer.subarray(0, length);
      }
    }
  }
}
