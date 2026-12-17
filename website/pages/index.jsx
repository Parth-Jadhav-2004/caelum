import { repo, newTab } from "../navigation";
import { Primitive } from "@radix-ui/react-primitive";
import valley from "../media/valley.webp";
import Head from "next/head";
import Landing from "../app";

export default function Home() {
  return (
    <>
      <Head>
        <meta charSet="utf-8" />
        <meta name="viewport" content="width=device-width, initial-scale=1" />
        <meta name="theme-color" content="#000000" />
        <title>Caelum — Voice dictation for Windows and Linux</title>
        <meta
          name="description"
          content="Caelum is open-source voice dictation for your desktop. See a spoken thought become a draft."
        />
        <link
          rel="canonical"
          href="https://parth-jadhav-2004.github.io/caelum/"
        />
        <meta
          name="twitter:title"
          content="Caelum — Voice dictation for Windows and Linux"
        />
        <meta
          name="twitter:description"
          content="Desktop dictation for the way you think. Watch a thought become a note."
        />
        <meta
          property="og:url"
          content="https://parth-jadhav-2004.github.io/caelum/"
        />
        <meta property="og:type" content="website" />
        <meta
          property="og:title"
          content="Caelum — Voice dictation for Windows and Linux"
        />
        <meta
          property="og:description"
          content="Desktop dictation for the way you think. Watch a thought become a note."
        />
        <meta
          property="og:image"
          content="https://parth-jadhav-2004.github.io/caelum/og.png"
        />
        <meta
          property="og:image:alt"
          content="Caelum voice dictation over a monochrome river valley."
        />
        <meta name="twitter:card" content="summary_large_image" />
        <meta
          name="twitter:image"
          content="https://parth-jadhav-2004.github.io/caelum/og.png"
        />
        <meta
          name="twitter:image:alt"
          content="Caelum voice dictation over a monochrome river valley."
        />
        <link rel="icon" href="/caelum/mark.svg" />
        <link rel="preload" as="image" href={valley.src} />
      </Head>
      <Landing />
      <noscript>
        <Primitive.a href={repo + "/releases/latest"} {...newTab}>
          Get the latest release
        </Primitive.a>
      </noscript>
    </>
  );
}
