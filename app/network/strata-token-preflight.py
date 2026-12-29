"""Use Strata's chat tokenizer with the reasoning history seen by generation."""

import copy
import sys
from contextvars import ContextVar
from pathlib import Path


def configure(server, scoped=False):
    counting_chat = ContextVar("counting_chat", default=None)
    make_handler = server.make_handler

    class PreflightService(server.Service):
        def encode_prompt(self, messages, tools, kwargs, store=True):
            request = counting_chat.get()
            if request is None or store:
                return super().encode_prompt(messages, tools, kwargs, store=store)
            # Generation restores omitted thinking. Use the same history
            # without changing its eviction order.
            snapshot = copy.copy(self)
            if scoped:
                body, principal = request
                with self.reasoning_lock:
                    snapshot.turn_reasoning = self.turn_reasoning.copy()
                scope = self._reasoning_scope(body, principal, tools)
                preserve = all(kwargs.get(key) is not False for key in
                               ("preserve_thinking", "preserve_reasoning", "preserved_thinking"))
                snapshot._restore_reasoning(messages, scope, preserve=preserve)
                ids, closed = self._encode_prompt(messages, tools, kwargs, store=False)
                thinking = server.thinking_enabled(kwargs) and not closed
            else:
                snapshot.recent_reasoning = self.recent_reasoning.copy()
                snapshot._restore_reasoning(messages, log=False)
                ids = super().encode_prompt(messages, tools, kwargs, store=False)
                thinking = server.thinking_enabled(kwargs)
            # Strata adds a forced tool prefix after this call. Match the
            # generation path's effective thinking state for that decision.
            kwargs["enable_thinking"] = thinking
            return ids

    def preflight_handler(service):
        class PreflightHandler(make_handler(service)):
            def _tokenize(self, req):
                context = None
                if "messages" in req:
                    context = (service.with_shared(req, "openai"), getattr(self, "key_id", None)) if scoped else True
                scope = counting_chat.set(context)
                try:
                    return super()._tokenize(req)
                finally:
                    counting_chat.reset(scope)

        return PreflightHandler

    server.Service = PreflightService
    server.make_handler = preflight_handler


def main():
    scoped = sys.argv[1] == "--scoped-reasoning"
    if scoped:
        sys.argv.pop(1)
    entry = Path(sys.argv.pop(1)).resolve()
    sys.argv[0] = str(entry)
    sys.path.insert(0, str(entry.parent.parent))
    from serve import server

    configure(server, scoped=scoped)
    return server.main()


if __name__ == "__main__":
    sys.exit(main())
