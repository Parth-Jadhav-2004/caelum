import { siteOrigin, repo, newTab } from "../navigation";
import { Primitive } from "@radix-ui/react-primitive";
import valley from "../media/valley.webp";
import PageHead from "../PageHead";
import Head from "next/head";
import Landing from "../app";

export default function Home() {
  return (
    <>
      <PageHead
        title="Caelum — Voice dictation for Windows and Linux"
        description="Caelum is open-source voice dictation for your desktop. See a spoken thought become a draft."
        socialDescription="Desktop dictation for the way you think. Watch a thought become a note."
        canonical={siteOrigin + "/"}
      />
      <Head>
        <meta charSet="utf-8" />
        <meta name="viewport" content="width=device-width, initial-scale=1" />
        <meta name="theme-color" content="#000000" />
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
