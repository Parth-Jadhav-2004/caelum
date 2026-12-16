"""Published tags are discovery hints. Only signed updates can be staged."""

import httpx
import pytest

from scripts import updates


def preview(version, **fields):
    return {"draft": False, "prerelease": True, "tag_name": "v" + version,
            "assets": [{"name": "update.json"}, {"name": "update.json.sig"}], **fields}


def versions(releases, *, latest=None, installed="0.4.0"):
    def respond(request):
        if request.url.path.endswith("/latest"):
            if not latest:
                return httpx.Response(404)
            return httpx.Response(200, json=preview(latest, prerelease=False))
        start = (int(request.url.params["page"]) - 1) * 20
        return httpx.Response(200, json=releases[start:start + 20])
    with httpx.Client(transport=httpx.MockTransport(respond)) as client:
        return [version for version, _ in updates.nightly_releases(client, {"version": installed})]


def test_only_published_signed_rc_tags_in_numeric_order_across_pages():
    releases = [
        preview("0.6.0-rc.2"), preview("0.5.0-rc.40"), preview("0.7.0-rc.1", draft=True),
        preview("0.9.0-rc.1", prerelease=False), preview("0.6.0-rc.123456", assets=[]),
        preview("0.7.0-rc.01"), preview("0.6.0-rc.3", assets=[{"name": "update.json"}]),
        *[preview(f"0.6.0-dev.{i}") for i in range(20)], preview("0.6.0-rc.10"),
    ]
    assert versions(releases, latest="0.5.0") == ["0.6.0-rc.10", "0.6.0-rc.2", "0.5.0"]
    assert versions(releases, latest="0.5.0", installed="0.6.0-rc.2") == ["0.6.0-rc.10"]


def test_promotion_supersedes_every_rc_of_its_base():
    releases = [preview("0.5.0-rc.10"), preview("0.5.0-rc.1")]
    assert versions(releases, latest="0.5.0", installed="0.5.0-rc.10") == ["0.5.0"]
    assert versions(releases, latest="0.5.0", installed="0.5.0") == []
    assert versions(releases, installed="0.5.1-rc.1") == []
    assert versions([*releases, preview("0.5.0", prerelease=False)], latest="0.4.0") == ["0.5.0"]
    assert versions(releases) == ["0.5.0-rc.10", "0.5.0-rc.1"]


def test_incomplete_discovery_is_not_reported_as_up_to_date():
    releases = [preview(f"0.6.0-dev.{n}") for n in range(100)]
    with pytest.raises(ValueError, match="release history"):
        versions(releases)
