import { writeFileSync } from "node:fs";
import { sections, siteOrigin, docUrl } from "./navigation.js";

const paths = ["/", ...sections.flatMap(([, links]) => links.map(([, slug]) => docUrl(slug)))];
const urls = paths.map(path => `  <url><loc>${siteOrigin}${path}</loc></url>`);
writeFileSync(new URL("./public/sitemap.xml", import.meta.url),
  `<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
${urls.join("\n")}
</urlset>
`);
writeFileSync(new URL("./public/robots.txt", import.meta.url),
  `User-agent: *\nAllow: /\nSitemap: ${siteOrigin}/sitemap.xml\n`);
