import { lazy, Suspense } from "react";
import type { ComponentProps } from "react";

const RememberCorrection = lazy(() =>
  import("./remember-correction").then((module) => ({ default: module.RememberCorrection })),
);

export function CorrectionAction(props: ComponentProps<typeof RememberCorrection>) {
  return (
    <Suspense fallback={null}>
      <RememberCorrection {...props} />
    </Suspense>
  );
}
