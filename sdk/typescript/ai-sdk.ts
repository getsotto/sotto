import type { LanguageModelV3 } from '@ai-sdk/provider';
import { BrokerError, type Broker } from './index.js';

function validateLimit(limit: number, ceiling: number): void {
  if (!Number.isInteger(limit) || limit < 1 || limit > ceiling) {
    throw new BrokerError('invalid_request');
  }
}

export function brokerModel(
  broker: Broker,
  { maxOutputTokens }: { maxOutputTokens: number },
): LanguageModelV3 {
  validateLimit(maxOutputTokens, 32768);
  return {
    specificationVersion: 'v3',
    provider: 'sotto.broker',
    modelId: broker.modelId,
    // Ask AI SDK to pass URLs through unchanged. Otherwise it downloads
    // attachments before doGenerate can reject non-text content.
    supportedUrls: { '*/*': [/.*/] },
    async doGenerate(options) {
      const { prompt, maxOutputTokens: requestedLimit = maxOutputTokens,
        headers, responseFormat, ...unsupported } = options;
      validateLimit(requestedLimit, maxOutputTokens);

      // generateText adds a user-agent even when the caller provides no headers.
      if (Object.values(unsupported).some(value => value !== undefined) ||
          Object.entries(headers ?? {}).some(([name, value]) =>
            name !== 'user-agent' || typeof value !== 'string' || !/^ai\/6\.\d+\.\d+$/u.test(value)) ||
          (responseFormat !== undefined && responseFormat.type !== 'text')) {
        throw new BrokerError('invalid_request');
      }

      const [message] = prompt;
      if (prompt.length !== 1 || message.role !== 'user' ||
          message.providerOptions !== undefined || message.content.length !== 1) {
        throw new BrokerError('invalid_request');
      }
      const [part] = message.content;
      if (part.type !== 'text' || part.providerOptions !== undefined) {
        throw new BrokerError('invalid_request');
      }

      const text = await broker.generate(part.text, requestedLimit);
      return {
        content: [{ type: 'text', text }],
        finishReason: { unified: 'other', raw: undefined },
        warnings: [],
        usage: {
          inputTokens: { total: undefined, noCache: undefined, cacheRead: undefined, cacheWrite: undefined },
          outputTokens: { total: undefined, text: undefined, reasoning: undefined },
        },
      };
    },
    async doStream() {
      throw new BrokerError('invalid_request');
    },
  };
}
