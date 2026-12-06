# NTPods AAP driver

Upstream: https://github.com/arctumn/ntpods

Prebuilt files extracted from the nightly release (published 2026-10-01):
https://github.com/arctumn/ntpods/releases/download/nightly/NTPods-Windows.zip

Included: NTPodsAAP.sys, NTPodsAAP.inf, ntpodsaap.cat. INF version 1.0.4.0.
No microphone drivers, daemon, or NTPods application are installed.

Source and build instructions:
https://github.com/arctumn/ntpods/tree/main/windows/drivers/aap

The release files are unsigned. The optional local preparation script signs the
SYS and catalog with a locally generated test certificate. It verifies catalog
membership before installation. The source repository copies remain unsigned.
Copyright NTPods contributors, GPL-3.0. See LICENSE.
