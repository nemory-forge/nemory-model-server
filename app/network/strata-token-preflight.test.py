"""Opt-in Qwen4 parity test using Strata's shipped mock engine and a real tokenizer."""

import argparse
import importlib.util
import json
import os
import secrets
import sys
import tempfile
from pathlib import Path
from urllib.request import ProxyHandler, Request, build_opener


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("control", type=Path)
    parser.add_argument("tokenizer", type=Path)
    args = parser.parse_args()
    control, tokenizer = args.control.resolve(), args.tokenizer.resolve()
    here = Path(__file__).resolve().parent
    spec = importlib.util.spec_from_file_location("nms_preflight", here / "strata-token-preflight.py")
    bridge = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(bridge)
    sys.path.insert(0, str(control))
    vocab = json.loads((tokenizer / "vocab.json").read_text(encoding="utf-8"))
    tokens = [None] * len(vocab)
    for token, index in vocab.items():
        tokens[index] = token
    merges = [line for line in (tokenizer / "merges.txt").read_text(encoding="utf-8").splitlines() if line]
    types = json.loads((tokenizer / "token_type.json").read_text(encoding="utf-8"))
    config = json.loads((tokenizer / "tokenizer.json").read_text(encoding="utf-8"))
    with tempfile.TemporaryDirectory(prefix="nms-strata-preflight-") as work:
        original_dir = Path.cwd()
        try:
            os.chdir(work)
            for key in list(os.environ):
                if key.startswith("STRATA_"):
                    del os.environ[key]
            os.environ.update(STRATA_HOME=work, STRATA_STATE_DIR=work, STRATA_DOCUMENTS_DIR=work,
                              STRATA_SETTINGS_FILE=str(Path(work) / "settings.json"))
            from serve import server
            from strata_tokenizer import Tokenizer

            tok = Tokenizer(tokens, merges, types, config.get("pre") or "qwen35",
                            config.get("special_ids") or None, normalizer=config.get("normalizer"))
            template = server.ChatTemplate(tokenizer / "chat_template.jinja")
            run_parity(server, tok, template, bridge)
        finally:
            os.chdir(original_dir)


def run_parity(server, tok, template, bridge):
    question = "Return the number from the test tool."
    tool = {"type": "function", "function": {"name": "get_number", "parameters": {"type": "object", "properties": {}}}}
    messages = [
        {"role": "user", "content": question},
        {"role": "assistant", "content": None, "tool_calls": [
            {"id": "call_number", "type": "function", "function": {"name": "get_number", "arguments": "{}"}}
        ]},
        {"role": "tool", "tool_call_id": "call_number", "content": '{"value":42}'},
    ]
    base = {"model": "qwen4-fixture", "messages": messages, "tools": [tool], "tool_choice": "auto",
            "temperature": 0, "max_tokens": 1}
    client = build_opener(ProxyHandler({}))
    context = 262144

    def exercise(label, requests, qualified):
        svc = server.Service(server.MockEngine(tok, "42.", max_context=context), tok, template, model_name=base["model"])
        svc.set_family("qwen4")
        svc.offline = True
        svc.api_key = secrets.token_urlsafe(24)
        normalized, normalized_tools, _ = server.openai_to_messages(svc.with_shared(base, "openai"))
        answer = normalized[1]
        history_key = svc._answer_key(answer.get("content"), answer.get("tool_calls"))
        thinking = "Use the tool output to answer the question."
        if hasattr(svc, "turn_reasoning"):
            principal = server.matched_key(svc.api_key, svc.api_key)
            scope = svc._reasoning_scope(base, principal, normalized_tools)
            prefix = svc._turn_digests(normalized[:1], scope)[0]
            history = svc.turn_reasoning
            history[svc._turn_key(prefix, history_key)] = thinking
            history[svc._turn_key(prefix, "another turn")] = "Separate turn."
        else:
            history = svc.recent_reasoning
            history[history_key] = [(question, thinking)]
            history["another turn"] = [(question, "Separate turn.")]
        original_order = list(history)
        httpd = server.serve(svc, host="127.0.0.1", port=0)

        def post(path, body):
            url = f"http://127.0.0.1:{httpd.server_address[1]}{path}"
            request = Request(url, json.dumps(body).encode(), headers={
                "Authorization": "Bearer " + svc.api_key, "Content-Type": "application/json",
            })
            with client.open(request, timeout=10) as response:
                return json.load(response)

        try:
            for effort, tool_choice in requests:
                body = {**base, "reasoning_effort": effort, "tool_choice": tool_choice}
                history_order = list(history)
                counted = post("/tokenize", body)
                assert counted["max_model_len"] == context
                assert counted["count"] == len(counted["tokens"])
                assert list(history) == history_order, "Preflight changed the live history order"
                measured = post("/v1/chat/completions", body)["usage"]["prompt_tokens"]
                if qualified:
                    assert measured == counted["count"], (label, effort, tool_choice, measured, counted["count"])
                else:
                    assert measured > counted["count"], "The fixture must exercise omitted reasoning"
                print(f"{label} {effort} {tool_choice}: tokenizer={counted['count']}, chat={measured}")
            assert list(history) != original_order, "Chat did not restore the fixture's hidden reasoning"
        finally:
            httpd.shutdown()
            httpd.server_close()

    exercise("upstream", [("high", "auto")], qualified=False)
    bridge.configure(server, scoped=hasattr(server.Service, "_reasoning_scope"))
    exercise("NMS", [("high", "auto"), ("none", "auto"), ("high", "required"), ("none", "required")], qualified=True)


if __name__ == "__main__":
    main()
