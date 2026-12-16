import type { LanguageModelV3 } from '@ai-sdk/provider';
import type { Broker } from '@sotto/broker';
import { brokerModel } from '@sotto/broker/ai-sdk';

export function modelFor(broker: Broker): LanguageModelV3 {
  return brokerModel(broker, { maxOutputTokens: 128 });
}
