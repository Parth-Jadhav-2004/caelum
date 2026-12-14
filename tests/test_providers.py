import asyncio
import gzip
import json
from unittest.mock import AsyncMock, Mock

import httpx
import pytest
from caelum.config import Config
from caelum.providers import MAX_JSON_DEPTH, ProviderError, Providers
from caelum.quality import validate_cleanup


@pytest.mark.parametrize(
    "raw,result,expected",
    [
        ("hello world", "Hello, world.", True),
        ("hello world", "", False),
        ("call 5551234 tomorrow", "Call 5551235 tomorrow.", False),
        ("use https://example.com/a", "Use https://example.com/b", False),
        ("hello", "Hello and welcome to my newsletter", False),
        ("नमस्ते world", "नमस्ते, world.", True),
        ("very very good", "Very good.", False),
    ],
)
def test_cleanup_validation(raw, result, expected):
    text, valid = validate_cleanup(raw, result)
    assert valid is expected
    if not expected:
        assert text == raw


@pytest.fixture
def config(monkeypatch):
    monkeypatch.setenv("GROQ_API_KEY", "test-not-a-secret")
    monkeypatch.setenv("OPENAI_API_KEY", "test-not-a-secret")
    cfg = Config()
    cfg.cleanup.model = "test-model"
    return cfg


async def test_bounded_provider_json_preserves_supported_payloads(config):
    requests = []

    def respond(request):
        requests.append(request)
        if request.url.path.endswith("/models"):
            return httpx.Response(200, json={"data": [{"id": "zeta"}, {"id": "alpha"}]})
        if request.url.path.endswith("/audio/transcriptions"):
            return httpx.Response(200, json={
                "text": "hello", "language": "en",
                "words": [{"word": "hello", "start": 0.1, "end": 0.5}],
                "segments": [{"no_speech_prob": 0.1}],
            })
        return httpx.Response(200, json={
            "choices": [{"message": {"content": "Hello."}}],
            "usage": {"prompt_tokens": 10, "completion_tokens": 2, "total_tokens": 12},
        })

    async with httpx.AsyncClient(transport=httpx.MockTransport(respond)) as client:
        provider = Providers(config, client)
        assert await provider.models(config.stt) == ["alpha", "zeta"]
        transcript = await provider.stt(b"\0" * 32000)
        assert (transcript.text, transcript.language) == ("hello", "en")
        assert transcript.words == [{"word": "hello", "start": 0.1, "end": 0.5}]
        assert await provider.cleanup(transcript.text) == ("Hello.", True)
        assert provider.metrics["token_usage"] == {
            "prompt_tokens": 10, "completion_tokens": 2, "total_tokens": 12,
        }
    assert all(request.headers["Accept-Encoding"] == "identity" for request in requests)


@pytest.mark.parametrize("operation,limit_name", [
    ("models", "MODEL_RESPONSE_BYTES"),
    ("stt", "STT_RESPONSE_BYTES"),
    ("cleanup", "CLEANUP_RESPONSE_BYTES"),
])
async def test_provider_response_byte_limits_stop_streaming(config, monkeypatch, operation, limit_name):
    class Stream(httpx.AsyncByteStream):
        reads = 0

        async def __aiter__(self):
            for chunk in (b"{", b" " * 32, b'"unread": true}'):
                self.reads += 1
                yield chunk

    monkeypatch.setattr(f"caelum.providers.{limit_name}", 32)
    stream = Stream()
    async with httpx.AsyncClient(transport=httpx.MockTransport(
        lambda _: httpx.Response(200, stream=stream)
    )) as client:
        provider = Providers(config, client)
        if operation == "cleanup":
            assert await provider.cleanup("hello") == ("hello", False)
            assert provider.metrics["cleanup_error"] == "invalid_response"
        else:
            with pytest.raises(ProviderError) as error:
                if operation == "models":
                    await provider.models(config.stt)
                else:
                    await provider.stt(b"\0" * 100)
            assert error.value.kind == "invalid_response"
    assert stream.reads == 2


async def test_provider_response_rejects_compression_and_deep_json(config):
    responses = iter([
        httpx.Response(
            200,
            headers={"content-encoding": "gzip"},
            stream=httpx.ByteStream(gzip.compress(b'{"data": []}')),
        ),
        httpx.Response(
            200,
            content=b'{"data":' + b"[" * MAX_JSON_DEPTH + b"]" * MAX_JSON_DEPTH + b"}",
        ),
    ])
    async with httpx.AsyncClient(transport=httpx.MockTransport(
        lambda _: next(responses)
    )) as client:
        provider = Providers(config, client)
        for _ in range(2):
            with pytest.raises(ProviderError) as error:
                await provider.models(config.stt)
            assert error.value.kind == "invalid_response"


@pytest.mark.parametrize(
    "encoding", ["utf-8", "utf-8-sig", "utf-16", "utf-16-le", "utf-32", "utf-32-le"]
)
async def test_provider_response_requires_utf8(config, encoding):
    model_id = "modèle"
    payload = json.dumps({"data": [{"id": model_id}]}, ensure_ascii=False).encode(encoding)
    transport = httpx.MockTransport(lambda _: httpx.Response(200, content=payload))
    async with httpx.AsyncClient(transport=transport) as client:
        provider = Providers(config, client)
        if encoding in {"utf-8", "utf-8-sig"}:
            assert await provider.models(config.stt) == [model_id]
        else:
            with pytest.raises(ProviderError) as error:
                await provider.models(config.stt)
            assert error.value.kind == "invalid_response"


@pytest.mark.parametrize("limit_name,body", [
    ("MAX_MODELS", {"data": [{"id": "first"}, {"id": "second"}]}),
    ("MAX_MODEL_ID_CHARS", {"data": [{"id": "long"}]}),
])
async def test_model_response_schema_limits(config, monkeypatch, limit_name, body):
    monkeypatch.setattr(f"caelum.providers.{limit_name}", 1)
    async with httpx.AsyncClient(transport=httpx.MockTransport(
        lambda _: httpx.Response(200, json=body)
    )) as client:
        with pytest.raises(ProviderError) as error:
            await Providers(config, client).models(config.stt)
    assert error.value.kind == "invalid_response"


@pytest.mark.parametrize("limit_name,body", [
    ("MAX_TRANSCRIPT_CHARS", {"text": "hello"}),
    ("MAX_TRANSCRIPT_WORDS", {"text": "ok", "words": [
        {"word": "one", "start": 0, "end": 0.1},
        {"word": "two", "start": 0.1, "end": 0.2},
    ]}),
    ("MAX_TRANSCRIPT_SEGMENTS", {"text": "ok", "segments": [
        {"no_speech_prob": 0.1}, {"no_speech_prob": 0.2},
    ]}),
    ("MAX_WORD_CHARS", {"text": "ok", "words": [
        {"word": "long", "start": 0, "end": 0.1},
    ]}),
    (None, {"text": "ok", "words": [
        {"word": "word", "start": 2, "end": 2.1},
    ]}),
])
async def test_transcript_response_schema_limits(config, monkeypatch, limit_name, body):
    if limit_name:
        monkeypatch.setattr(
            f"caelum.providers.{limit_name}", 1 if limit_name != "MAX_TRANSCRIPT_CHARS" else 4
        )
    async with httpx.AsyncClient(transport=httpx.MockTransport(
        lambda _: httpx.Response(200, json=body)
    )) as client:
        with pytest.raises(ProviderError) as error:
            await Providers(config, client).stt(b"\0" * 100)
    assert error.value.kind == "invalid_response"


@pytest.mark.parametrize("body,limit_name", [
    ({"choices": [
        {"message": {"content": "Hello."}}, {"message": {"content": "Hello."}},
    ]}, "MAX_CLEANUP_CHOICES"),
    ({"choices": [{"message": {"content": "Hello."}}]}, "MAX_CLEANUP_CHARS"),
])
async def test_cleanup_response_schema_limits(config, monkeypatch, body, limit_name):
    monkeypatch.setattr(f"caelum.providers.{limit_name}", 1)
    async with httpx.AsyncClient(transport=httpx.MockTransport(
        lambda _: httpx.Response(200, json=body)
    )) as client:
        provider = Providers(config, client)
        assert await provider.cleanup("hello") == ("hello", False)
        assert provider.metrics["cleanup_error"] == "invalid_response"


async def test_stt_file_upload_offsets_and_no_streaming(config):
    config.stt.vocabulary = "Caelum, PyTorch"

    def respond(request):
        assert request.url.path.endswith("/audio/transcriptions")
        assert b'filename="dictation.wav"' in request.content
        assert b'name="prompt"\r\n\r\nCaelum, PyTorch' in request.content
        assert b"RIFF" in request.content
        return httpx.Response(
            200, json={"text": "hello", "words": [{"word": "hello", "start": 0.1, "end": 0.5}]}
        )

    async with httpx.AsyncClient(transport=httpx.MockTransport(respond)) as client:
        provider = Providers(config, client)
        result = await provider.stt(b"\0" * 32000, start=16000)
        assert result.words[0]["start"] == 1.1
        assert result.end == 32000
        assert provider.metrics["http_calls"] == 1
        assert "hello" not in json.dumps(provider.metrics)


async def test_rate_limit_bounded_retry(config, monkeypatch):
    calls = 0

    async def no_sleep(seconds):
        pass

    monkeypatch.setattr("caelum.providers.asyncio.sleep", no_sleep)

    def respond(request):
        nonlocal calls
        calls += 1
        if calls < 3:
            return httpx.Response(429)
        return httpx.Response(200, json={"text": "ok"})

    async with httpx.AsyncClient(transport=httpx.MockTransport(respond)) as client:
        provider = Providers(config, client)
        assert (await provider.stt(b"\0" * 1000)).text == "ok"
        assert calls == 3
        assert provider.metrics["retries"] == 2


async def test_error_is_sanitized(config):
    def respond(request):
        return httpx.Response(500, text="secret-provider-body audio transcript")

    async with httpx.AsyncClient(transport=httpx.MockTransport(respond)) as client:
        provider = Providers(config, client)
        with pytest.raises(ProviderError) as error:
            await provider.stt(b"\0" * 100)
        assert "secret-provider-body" not in str(error.value)


async def test_cleanup_timeout_falls_back(config):
    config.cleanup.timeout_seconds = 0.2

    async def respond(request):
        await asyncio.sleep(1)
        return httpx.Response(200)

    async with httpx.AsyncClient(transport=httpx.MockTransport(respond)) as client:
        provider = Providers(config, client)
        states = []
        text, refined = await provider.cleanup("actual words", lambda: states.append("refining"))
        assert text == "actual words" and not refined
        assert states == ["refining"]
        assert provider.metrics["cleanup_ms"] < 400


async def test_cleanup_unconfigured_does_not_claim_refinement(config):
    config.cleanup.model = ""
    async with httpx.AsyncClient() as client:
        provider = Providers(config, client)
        states = []
        assert await provider.cleanup("hello", lambda: states.append("refining")) == (
            "hello",
            False,
        )
        assert states == []


@pytest.mark.parametrize(
    "status,body,kind",
    [
        (401, {}, "invalid_key"),
        (403, {}, "permission"),
        (402, {}, "quota"),
        (429, {}, "rate_limit"),
        (429, {"error": {"code": "insufficient_quota"}}, "quota"),
        (503, {}, "unavailable"),
        (404, {}, "model"),
    ],
)
async def test_provider_failure_categories(config, monkeypatch, status, body, kind):
    monkeypatch.setattr("caelum.providers.asyncio.sleep", AsyncMock())
    async with httpx.AsyncClient(
        transport=httpx.MockTransport(lambda request: httpx.Response(status, json=body))
    ) as client:
        provider = Providers(config, client)
        with pytest.raises(ProviderError) as error:
            await provider.stt(b"\0" * 100)
        assert error.value.kind == kind
        with pytest.raises(ProviderError) as error:
            await provider.models(config.stt)
        assert error.value.kind == kind


async def test_retry_after_is_honored(config, monkeypatch):
    sleep = AsyncMock()
    monkeypatch.setattr("caelum.providers.asyncio.sleep", sleep)
    responses = iter(
        [
            httpx.Response(429, headers={"Retry-After": "2"}),
            httpx.Response(200, json={"text": "ok"}),
        ]
    )
    async with httpx.AsyncClient(
        transport=httpx.MockTransport(lambda request: next(responses))
    ) as client:
        assert (await Providers(config, client).stt(b"\0" * 100)).text == "ok"
    sleep.assert_awaited_once_with(2.0)


@pytest.mark.parametrize(
    "failure,kind",
    [
        (httpx.ConnectError, "offline"),
        (httpx.ReadTimeout, "timeout"),
    ],
)
async def test_transport_failure_categories(config, failure, kind):
    def respond(request):
        raise failure("sensitive details", request=request)

    async with httpx.AsyncClient(transport=httpx.MockTransport(respond)) as client:
        provider = Providers(config, client)
        with pytest.raises(ProviderError) as error:
            await provider.stt(b"\0" * 100)
        assert error.value.kind == kind
        assert "sensitive" not in str(error.value)
        assert await provider.cleanup("hello") == ("hello", False)
        assert provider.metrics["cleanup_error"] == kind


@pytest.mark.parametrize(
    "host,token_field,store",
    [
        ("api.groq.com/openai", "max_tokens", False),
        ("api.openai.com", "max_completion_tokens", True),
        ("custom.example", "max_tokens", False),
    ],
)
async def test_cleanup_request_fields(config, host, token_field, store):
    config.cleanup.base_url = f"https://{host}/v1"
    config.cleanup.reasoning_effort = ""

    def respond(request):
        body = json.loads(request.content)
        assert token_field in body
        assert ("store" in body) is store
        assert "reasoning_effort" not in body
        return httpx.Response(200, json={"choices": [{"message": {"content": "Hello."}}]})

    async with httpx.AsyncClient(transport=httpx.MockTransport(respond)) as client:
        assert await Providers(config, client).cleanup("hello") == ("Hello.", True)


async def test_missing_cleanup_key_falls_back_without_request(config, monkeypatch):
    monkeypatch.delenv(config.cleanup.key_env)
    respond = Mock()
    async with httpx.AsyncClient(transport=httpx.MockTransport(respond)) as client:
        provider = Providers(config, client)
        assert await provider.cleanup("hello") == ("hello", False)
        assert provider.metrics["cleanup_error"] == "missing_key"
        respond.assert_not_called()


@pytest.mark.parametrize("effort,expected", [("none", None), ("low", "low"), ("max", None)])
async def test_groq_refinement_reasoning_fields(config, effort, expected):
    config.cleanup.model = "openai/gpt-oss-20b"
    config.cleanup.reasoning_effort = effort

    def respond(request):
        body = json.loads(request.content)
        assert body.get("reasoning_effort") == expected
        assert "store" not in body and "max_completion_tokens" not in body
        return httpx.Response(200, json={"choices": [{"message": {"content": "Hello."}}]})

    async with httpx.AsyncClient(transport=httpx.MockTransport(respond)) as client:
        assert await Providers(config, client).cleanup("hello") == ("Hello.", True)


async def test_retry_after_longer_than_deadline_does_not_retry_early(config):
    config.stt.timeout_seconds = 0.02
    respond = Mock(return_value=httpx.Response(429, headers={"Retry-After": "60"}))
    async with httpx.AsyncClient(transport=httpx.MockTransport(respond)) as client:
        # Keep thread-pool startup for credential lookup outside this 20 ms test.
        provider = Providers(config, client)
        provider.headers = AsyncMock(return_value={})
        with pytest.raises(ProviderError) as error:
            await provider.stt(b"\0" * 100)
        assert error.value.kind == "timeout"
    assert respond.call_count == 1


async def test_cleanup_key_lookup_is_bounded_by_cleanup_deadline(config, monkeypatch):
    from unittest.mock import AsyncMock

    config.cleanup.timeout_seconds = 0.02

    async def slow_lookup(_):
        await asyncio.sleep(1)

    async with httpx.AsyncClient() as client:
        provider = Providers(config, client)
        monkeypatch.setattr(provider, "headers", AsyncMock(side_effect=slow_lookup))
        assert await provider.cleanup("hello") == ("hello", False)
        assert provider.metrics["cleanup_error"] == "timeout"
        assert provider.metrics["cleanup_ms"] < 200


async def test_contributor_requires_consent_for_exact_model_and_endpoint(config):
    from caelum.providers import contributor_scope

    config.cleanup.model = "meta/muse-spark-contributor"
    requests = []

    def respond(request):
        requests.append(request)
        return httpx.Response(200, json={"choices": [{"message": {"content": "Hello."}}]})

    async with httpx.AsyncClient(transport=httpx.MockTransport(respond)) as client:
        provider = Providers(config, client)
        assert await provider.cleanup("hello") == ("hello", False)
        assert requests == []
        assert provider.metrics["cleanup_error"] == "consent_required"
        config.cleanup.contributor_consent = contributor_scope(config.cleanup)
        assert await provider.cleanup("hello") == ("Hello.", True)
        assert len(requests) == 1
        config.cleanup.base_url = "https://other.example/v1"
        assert await provider.cleanup("hello") == ("hello", False)
        config.cleanup.contributor_consent = contributor_scope(config.cleanup)
        config.cleanup.model += "-new"
        assert await provider.cleanup("hello") == ("hello", False)
        assert len(requests) == 1


@pytest.mark.parametrize("status", [400, 401, 403, 429, 500])
async def test_provider_errors_and_metrics_omit_sensitive_content(config, caplog, capsys, status):
    sentinel = "PRIVATE_AUDIO_TRANSCRIPT_PROMPT_AND_KEY"
    async with httpx.AsyncClient(transport=httpx.MockTransport(
        lambda _: httpx.Response(status, json={"error": {"message": sentinel}})
    )) as client:
        provider = Providers(config, client)
        assert await provider.cleanup(sentinel) == (sentinel, False)
        with pytest.raises(ProviderError) as error:
            await provider.models(config.stt)
        assert sentinel not in str(error.value)
        assert sentinel not in json.dumps(provider.metrics)
    assert sentinel not in caplog.text
    assert sentinel not in str(capsys.readouterr())


@pytest.mark.parametrize("text", ["if ready:\n    launch()", "\tlaunch()\n", "value = 2  # note\n\n"])
async def test_code_cleanup_preserves_whitespace(config, text):
    def respond(request):
        return httpx.Response(200, json={"choices": [{"message": {"content": text}}]})
    async with httpx.AsyncClient(transport=httpx.MockTransport(respond)) as client:
        provider = Providers(config, client)
        assert await provider.cleanup(text) == (text, True)


@pytest.mark.parametrize("response,expected", [
    ("\n\nHello.\n", ("\n\nHello.\n", True)),
    ("Hello.", ("\n\nHello.\n", True)),
    ("Unrelated invented text.", ("\n\nhello\n", False)),
])
async def test_online_cleanup_preserves_dictated_boundary_breaks(config, response, expected):
    transport = httpx.MockTransport(
        lambda _: httpx.Response(200, json={"choices": [{"message": {"content": response}}]})
    )
    async with httpx.AsyncClient(transport=transport) as client:
        provider = Providers(config, client)
        assert await provider.cleanup("New paragraph, hello, new line.") == expected


@pytest.mark.parametrize("result", ["", "   ", "unrelated fabricated words", "bad\x00text"])
def test_code_cleanup_rejection_preserves_raw_whitespace(result):
    raw = "if ready:\n\tlaunch()\n"
    assert validate_cleanup(raw, result) == (raw, False)


@pytest.mark.parametrize("response,valid", [
    ("Hello there.\n\nWorld.\nAgain.", True),
    ("Hello there. World.\nAgain.", False),
    ("Hello there.\nWorld.\nAgain.", False),
    ("Hello\n\nthere. World.\nAgain.", False),
])
async def test_internal_command_breaks_survive_cleanup(config, response, valid):
    dictated = "hello there. New paragraph. world. New line. again."
    fallback = "hello there.\n\nworld.\nagain."
    transport = httpx.MockTransport(
        lambda _: httpx.Response(200, json={"choices": [{"message": {"content": response}}]})
    )
    async with httpx.AsyncClient(transport=transport) as client:
        assert await Providers(config, client).cleanup(dictated) == (
            response if valid else fallback, valid,
        )


@pytest.mark.parametrize("raw,changed", [
    ("use retry_count here", "Use RETRY_COUNT here."),
    ("call getToken now", "Call gettoken now."),
    ("compile with C++ today", "Compile with C today."),
    ("set `x != y` as the condition", "Set `x == y` as the condition."),
    ("if ready:\n    launch()", "If ready:\nlaunch()"),
    ("compare x != y here", "Compare x == y here."),
    ("run launch() now", "```\nrun launch() now\n```"),
])
def test_automatic_cleanup_rejects_changed_code(raw, changed):
    assert validate_cleanup(raw, changed) == (raw, False)


async def test_code_layout_survives_transcription_and_cleanup(config):
    raw = "if ready:\n    launch()\n"

    def respond(request):
        if request.url.path.endswith("/audio/transcriptions"):
            return httpx.Response(200, json={"text": raw})
        assert json.loads(request.content)["messages"][-1]["content"] == raw
        return httpx.Response(200, json={"choices": [{"message": {"content": raw}}]})

    async with httpx.AsyncClient(transport=httpx.MockTransport(respond)) as client:
        provider = Providers(config, client)
        transcript = await provider.stt(b"\0" * 1000)
        assert await provider.cleanup(transcript.text) == (raw, True)


@pytest.mark.parametrize("outcome", ["accepted", "disabled", "timeout", "http_error", "rejected", "length"])
async def test_replacements_follow_refinement_and_stay_out_of_requests(config, outcome):
    config.stt.vocabulary = "Example"
    config.cleanup.replacements = {"sea lum": "private_ID", "private_ID": "cascade"}
    if outcome == "disabled":
        config.cleanup.model = ""

    def respond(request):
        assert b"private_ID" not in request.content and b"cascade" not in request.content
        if request.url.path.endswith("transcriptions"):
            assert b"Example" in request.content
            return httpx.Response(200, json={"text": "use sea lum and sea lum"})
        assert outcome != "disabled"
        assert b"Example" not in request.content
        if outcome == "timeout":
            raise httpx.ReadTimeout("timeout")
        if outcome == "http_error":
            return httpx.Response(503)
        choice = {"message": {"content": "Use SEA LUM and sea lum."}}
        if outcome == "rejected":
            choice["message"]["content"] = "Discard the whole message"
        if outcome == "length":
            choice["finish_reason"] = "length"
        return httpx.Response(200, json={"choices": [choice]})

    async with httpx.AsyncClient(transport=httpx.MockTransport(respond)) as client:
        provider = Providers(config, client, credential_resolver=lambda _: "test")
        raw = (await provider.stt(bytes(320))).text
        text, refined = await provider.cleanup(raw)
        assert refined is (outcome == "accepted")
        assert text == ("Use private_ID and private_ID." if refined else "use private_ID and private_ID")


@pytest.mark.parametrize("primary", ["online", "local"])
@pytest.mark.parametrize("online_rules", [False, True])
async def test_scope_follows_successful_fallback_engine(config, primary, online_rules):
    from caelum.providers import Transcript

    config.stt.engine = primary
    config.stt.fallback = "local" if primary == "online" else "online"
    config.cleanup.online_replacements = online_rules
    config.cleanup.replacements = {"sea lum": "Caelum"}
    config.cleanup.model = ""
    provider = Providers(config, client=AsyncMock())
    failure_kind = "offline" if primary == "online" else "missing_model"
    setattr(provider, f"_{primary}_stt", AsyncMock(side_effect=ProviderError("failed", failure_kind)))
    setattr(provider, f"_{config.stt.fallback}_stt", AsyncMock(return_value=Transcript("sea lum", [])))
    raw = (await provider.stt(b"audio")).text
    assert provider.metrics["fallback"] == config.stt.fallback
    expected = "Caelum" if online_rules or config.stt.fallback == "local" else "sea lum"
    assert await provider.cleanup(raw) == (expected, False)
    provider.client.stream.assert_not_called()


async def test_rules_apply_after_deterministic_online_list_without_upload(config):
    config.cleanup.replacements = {"first": "wrong order", "sea lum": "Caelum", "Caelum": "cascade"}
    provider = Providers(config, client=AsyncMock())
    raw = "shopping list first sea lum second onion third oil"
    text, refined = await provider.cleanup(raw)
    assert refined and text == "Shopping list:\n\n1. Caelum\n2. Onion\n3. Oil"
    provider.client.stream.assert_not_called()
