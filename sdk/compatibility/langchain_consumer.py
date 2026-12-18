import asyncio
import io
from importlib.metadata import version
import unittest

from langchain_core.prompts import PromptTemplate
from langchain_core.runnables import RunnableLambda

from sotto_broker import Broker, BrokerError
from sotto_broker.langchain import broker_runnable


class InstalledLangChainConsumer(unittest.TestCase):
    def setUp(self):
        self.replies = io.BytesIO(
            '{"text":"Olá"}\n{"error":"denied"}\n{"text":"next"}\n'.encode("utf-8")
        )
        self.requests = io.BytesIO()
        self.broker = Broker(self.replies, self.requests, "model-1")
        self.runnable = broker_runnable(self.broker, max_output_tokens=32768)

    def test_text_pipeline_denial_and_async(self):
        self.assertIsInstance(self.runnable, RunnableLambda)
        prompt = PromptTemplate.from_template("{word}\n")
        chain = prompt | RunnableLambda(lambda value: value.to_string()) | self.runnable
        self.assertEqual(chain.invoke({"word": "café"}), "Olá")

        with self.assertRaises(BrokerError) as caught:
            self.runnable.invoke("restricted")
        self.assertEqual(caught.exception.code, "denied")

        self.assertEqual(asyncio.run(self.runnable.ainvoke("next")), "next")
        self.assertEqual(
            self.requests.getvalue(),
            (
                '{"model":"model-1","input":"café\\n","max_output_tokens":32768}\n'
                '{"model":"model-1","input":"restricted","max_output_tokens":32768}\n'
                '{"model":"model-1","input":"next","max_output_tokens":32768}\n'
            ).encode("utf-8"),
        )

    def test_invalid_input_never_touches_pipes(self):
        prompt_value = PromptTemplate.from_template("{word}").invoke({"word": "café"})
        for value in (prompt_value, {"word": "café"}, b"text", None, ""):
            with self.subTest(value=value), self.assertRaises(BrokerError) as caught:
                self.runnable.invoke(value)
            self.assertEqual(caught.exception.code, "invalid_request")

        for limit in (True, 0, -1, 32769, 1.0, "1", None):
            with self.subTest(limit=limit), self.assertRaises(BrokerError) as caught:
                broker_runnable(self.broker, max_output_tokens=limit)
            self.assertEqual(caught.exception.code, "invalid_request")

        self.assertEqual(self.requests.getvalue(), b"")
        self.assertEqual(self.replies.tell(), 0)


if __name__ == "__main__":
    print(f"LangChain Core {version('langchain-core')}", flush=True)
    unittest.main()
