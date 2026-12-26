import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { docUrl, sections, siteOrigin } from "./navigation.js";

const guides = sections.flatMap(([, links]) =>
  links.map(([label, slug]) => [docUrl(slug), label + " | Caelum Docs"]),
);

// Check the static response a crawler sees before React runs.
for (const [route, title] of [["/", "Caelum \u2014 Voice dictation for Windows and Linux"], ...guides]) {
  test("share metadata for " + route, () => {
    const file = route === "/" ? "index" : route.slice(1, -1);
    const url = new URL("./.next/server/pages/" + file + ".html", import.meta.url);
    const [head] = readFileSync(url, "utf8").split("</head>");
    const tags = head.match(/<(?:meta|link)\b[^>]*>/g);
    function value(key) {
      const matches = tags.filter(tag => tag.includes('="' + key + '"'));
      assert.equal(matches.length, 1, key);
      const content = matches[0].match(/(?:content|href)="([^"]+)"/)?.[1];
      assert.ok(content, key);
      return content;
    }

    assert.deepEqual([...head.matchAll(/<title[^>]*>(.*?)<\/title>/g)].map(m => m[1]), [title]);
    assert.equal(value("icon"), "/favicon.svg");
    assert.equal(value("canonical"), siteOrigin + route);
    assert.equal(value("og:url"), siteOrigin + route);
    assert.equal(value("twitter:card"), "summary_large_image");
    assert.equal(value("og:title"), title);
    assert.equal(value("twitter:title"), title);
    assert.equal(value("twitter:description"), value("og:description"));
    if (route !== "/") assert.equal(value("og:description"), value("description"));
    assert.equal(value("twitter:image"), value("og:image"));
    assert.equal(value("og:image").split("?")[0], siteOrigin + "/og.png");
    assert.equal(value("twitter:image:alt"), value("og:image:alt"));
  });
}
