"""Optional LangChain Core integration for the Sotto broker."""

from langchain_core.runnables import RunnableLambda

from . import Broker, BrokerError

__all__ = ["broker_runnable"]


def broker_runnable(broker: Broker, *, max_output_tokens: int) -> RunnableLambda[str, str]:
    """Wrap a broker as a text-to-text runnable with an explicit output limit."""
    if type(max_output_tokens) is not int or not 1 <= max_output_tokens <= 32768:
        raise BrokerError("invalid_request")

    def generate(text: str) -> str:
        if type(text) is not str:
            raise BrokerError("invalid_request")
        return broker.generate(text, max_output_tokens)

    return RunnableLambda(generate)
