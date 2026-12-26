import Head from "next/head";
import { siteOrigin } from "./navigation";

const previewImage = siteOrigin + "/og.png?v=3";
const imageAlt = "Caelum voice dictation over a monochrome river valley.";

export default function PageHead({
  title,
  description,
  socialDescription = description,
  canonical,
}) {
  return (
    <Head>
      <title>{title}</title>
      <meta name="description" content={description} />
      <link rel="canonical" href={canonical} />
      <link rel="icon" href="/favicon.svg" />
      <meta property="og:url" content={canonical} />
      <meta property="og:type" content="website" />
      <meta property="og:title" content={title} />
      <meta property="og:description" content={socialDescription} />
      <meta property="og:image" content={previewImage} />
      <meta property="og:image:alt" content={imageAlt} />
      <meta name="twitter:card" content="summary_large_image" />
      <meta name="twitter:title" content={title} />
      <meta name="twitter:description" content={socialDescription} />
      <meta name="twitter:image" content={previewImage} />
      <meta name="twitter:image:alt" content={imageAlt} />
    </Head>
  );
}
