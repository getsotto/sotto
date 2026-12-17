import { Broker, BrokerError } from '@sotto/broker';

export async function generate(replies: ReadableStream<Uint8Array>, requests: WritableStream<Uint8Array>): Promise<string> {
  const broker = new Broker(replies, requests, 'model-1');
  try {
    return await broker.generate('café', 1);
  } catch (error) {
    if (error instanceof BrokerError && error.code === 'denied') return '';
    throw error;
  } finally {
    broker.close();
  }
}
