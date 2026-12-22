"""Use Strata's chat tokenizer with the reasoning history seen by generation."""

import copy
import sys
from contextvars import ContextVar
from pathlib import Path


def configure(server):
    counting_chat = ContextVar("counting_chat", default=False)
    make_handler = server.make_handler

    class PreflightService(server.Service):
        def encode_prompt(self, messages, tools, kwargs, store=True):
            if not counting_chat.get() or store:
                return super().encode_prompt(messages, tools, kwargs, store=store)
            # Generation restores omitted thinking. Use the same history
            # without changing its eviction order.
            snapshot = copy.copy(self)
            snapshot.recent_reasoning = self.recent_reasoning.copy()
            snapshot._restore_reasoning(messages, log=False)
            ids = super().encode_prompt(messages, tools, kwargs, store=False)
            # Strata adds a forced tool prefix after this call. Match the
            # generation path's effective thinking state for that decision.
            kwargs["enable_thinking"] = server.thinking_enabled(kwargs)
            return ids

    def preflight_handler(service):
        class PreflightHandler(make_handler(service)):
            def _tokenize(self, req):
                scope = counting_chat.set("messages" in req)
                try:
                    return super()._tokenize(req)
                finally:
                    counting_chat.reset(scope)

        return PreflightHandler

    server.Service = PreflightService
    server.make_handler = preflight_handler


def main():
    entry = Path(sys.argv.pop(1)).resolve()
    sys.argv[0] = str(entry)
    sys.path.insert(0, str(entry.parent.parent))
    from serve import server

    configure(server)
    return server.main()


if __name__ == "__main__":
    sys.exit(main())
