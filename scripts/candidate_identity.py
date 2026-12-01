"""Identity shared by the promoted Linux and Windows packages and their manifests."""

import base64
import os
import re


def candidate_fields():
    rc = os.environ.get("CAELUM_RC_NUMBER", "")
    if not rc:
        return {}
    run, attempt = os.environ["GITHUB_RUN_ID"], os.environ["GITHUB_RUN_ATTEMPT"]
    if not all(re.fullmatch(r"[1-9][0-9]*", value) for value in (rc, run, attempt)):
        raise ValueError("Invalid candidate build identity")
    public = os.environ.get("CAELUM_NIGHTLY_PUBLIC_KEY", "").strip().replace("\r\n", "\n")
    if public:
        # Only the public SPKI encoding may enter package metadata and provenance.
        pem = re.fullmatch(r"-----BEGIN PUBLIC KEY-----\n([A-Za-z0-9+/=]+)\n-----END PUBLIC KEY-----", public)
        der = base64.b64decode(pem[1], validate=True) if pem else b""
        if len(der) != 44 or not der.startswith(bytes.fromhex("302a300506032b6570032100")):
            raise ValueError("CAELUM_NIGHTLY_PUBLIC_KEY must contain an Ed25519 public PEM")
    return {"rc_number": rc, "build": f"{run}.{attempt}", "nightly_public_key": public}
