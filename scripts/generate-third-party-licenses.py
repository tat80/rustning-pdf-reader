#!/usr/bin/env python3
"""Generate THIRD_PARTY_LICENSES.txt from Cargo.lock metadata.

Collects every registry package in the lockfile, reads the license
files shipped in each crate, and writes one text file with the
package list followed by the deduplicated license texts. Run after
dependency updates; the output is committed and embedded in the app.
"""
import json
import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

# Ubuntu Font Licence 1.0 full text. epaint_default_fonts embeds
# Ubuntu-Light.ttf but its crate does not ship the licence text in the
# package root, so it is reproduced here.
UBUNTU_FONT_NOTICE = (
    "Copyright 2011 Canonical Ltd.  Licensed under the Ubuntu Font Licence 1.0")
UBUNTU_FONT_LICENCE = r"""-------------------------------
UBUNTU FONT LICENCE Version 1.0
-------------------------------

PREAMBLE
This licence allows the licensed fonts to be used, studied, modified and
redistributed freely. The fonts, including any derivative works, can be
bundled, embedded, and redistributed provided the terms of this licence
are met. The fonts and derivatives, however, cannot be released under
any other licence. The requirement for fonts to remain under this
licence does not require any document created using the fonts or their
derivatives to be published under this licence, as long as the primary
purpose of the document is not to be a vehicle for the distribution of
the fonts.

DEFINITIONS
"Font Software" refers to the set of files released by the Copyright
Holder(s) under this licence and clearly marked as such. This may
include source files, build scripts and documentation.

"Original Version" refers to the collection of Font Software components
as received under this licence.

"Modified Version" refers to any derivative made by adding to, deleting,
or substituting -- in part or in whole -- any of the components of the
Original Version, by changing formats or by porting the Font Software to
a new environment.

"Copyright Holder(s)" refers to all individuals and companies who have a
copyright ownership of the Font Software.

"Substantially Changed" refers to Modified Versions which can be easily
identified as dissimilar to the Font Software by users of the Font
Software comparing the Original Version with the Modified Version.

To "Propagate" a work means to do anything with it that, without
permission, would make you directly or secondarily liable for
infringement under applicable copyright law, except executing it on a
computer or modifying a private copy. Propagation includes copying,
distribution (with or without modification and with or without charging
a redistribution fee), making available to the public, and in some
countries other activities as well.

PERMISSION & CONDITIONS
This licence does not grant any rights under trademark law and all such
rights are reserved.

Permission is hereby granted, free of charge, to any person obtaining a
copy of the Font Software, to propagate the Font Software, subject to
the below conditions:

1) Each copy of the Font Software must contain the above copyright
notice and this licence. These can be included either as stand-alone
text files, human-readable headers or in the appropriate machine-
readable metadata fields within text or binary files as long as those
fields can be easily viewed by the user.

2) The font name complies with the following:
(a) The Original Version must retain its name, unmodified.
(b) Modified Versions which are Substantially Changed must be renamed to
avoid use of the name of the Original Version or similar names entirely.
(c) Modified Versions which are not Substantially Changed must be
renamed to both (i) retain the name of the Original Version and (ii) add
additional naming elements to distinguish the Modified Version from the
Original Version. The name of such Modified Versions must be the name of
the Original Version, with "derivative X" where X represents the name of
the new work, appended to that name.

3) The name(s) of the Copyright Holder(s) and any contributor to the
Font Software shall not be used to promote, endorse or advertise any
Modified Version, except (i) as required by this licence, (ii) to
acknowledge the contribution(s) of the Copyright Holder(s) or (iii) with
their explicit written permission.

4) The Font Software, modified or unmodified, in part or in whole, must
be distributed entirely under this licence, and must not be distributed
under any other licence. The requirement for fonts to remain under this
licence does not affect any document created using the Font Software,
except any version of the Font Software extracted from a document
created using the Font Software may only be distributed under this
licence.

TERMINATION
This licence becomes null and void if any of the above conditions are
not met.

DISCLAIMER
THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
COPYRIGHT, PATENT, TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL THE
COPYRIGHT HOLDER BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
INCLUDING ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL
DAMAGES, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM OTHER
DEALINGS IN THE FONT SOFTWARE."""

meta = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--format-version", "1", "--locked"],
    cwd=ROOT, encoding="utf-8"))
packages = [p for p in meta["packages"] if p.get("source")]
packages.sort(key=lambda p: (p["name"].lower(), p["version"]))

texts = {}   # text -> [package labels]
missing = []
listing = []
for pkg in packages:
    label = f'{pkg["name"]} {pkg["version"]}'
    listing.append(f'{label} - {pkg.get("license") or "see license file"}')
    crate_dir = os.path.dirname(pkg["manifest_path"])
    found = []
    for root_dir, dirs, files in os.walk(crate_dir):
        dirs.sort()
        for name in sorted(files):
            upper = name.upper()
            # "OFL.txt" and "*-license.txt" are used by font crates.
            if upper.startswith("OFL") or any(
                    key in upper for key in ("LICENSE", "LICENCE", "COPYING", "NOTICE")):
                with open(os.path.join(root_dir, name), encoding="utf-8", errors="replace") as f:
                    found.append(f.read().strip())
    if pkg.get("license_file"):
        path = os.path.join(crate_dir, pkg["license_file"])
        if os.path.isfile(path):
            with open(path, encoding="utf-8", errors="replace") as f:
                found.append(f.read().strip())
    if not found:
        missing.append(label)
        authors = ", ".join(pkg.get("authors") or []) or "the crate authors"
        found.append(
            f"{label}\nCopyright (c) {authors}\n"
            f"License: {pkg.get('license') or 'see crate metadata'}\n"
            "(No license file shipped in the crate package; the "
            "standard text of the named license is reproduced "
            "elsewhere in this file.)")
    for text in found:
        texts.setdefault(text, []).append(label)

out = []
out.append("Third-party licenses for Rustning PDF Reader")
out.append("=" * 60)
out.append("")
out.append("This file lists the third-party crates in Cargo.lock (including")
out.append("build-only and target-specific crates) and reproduces their")
out.append("license texts. The project's own code is MIT OR Apache-2.0")
out.append("(see LICENSE-MIT / LICENSE-APACHE).")
out.append("")
out.append("Bundled fonts and icons:")
out.append("- Noto Sans JP: SIL Open Font License 1.1 (fonts/OFL.txt)")
out.append("- Material Symbols Rounded: Apache-2.0 (Copyright 2026 Google LLC)")
out.append("- eframe default fonts: OFL-1.1 and Ubuntu Font Licence")
out.append("  (via the epaint_default_fonts crate below)")
out.append("")
out.append(f"Crates ({len(packages)}):")
out.extend("- " + line for line in listing)
if missing:
    out.append("")
    out.append("Crates without a license file in the package (license")
    out.append("expression above applies; standard texts follow):")
    out.extend("- " + label for label in missing)
out.append("")
out.append("=" * 60)
out.append("License texts")
out.append("=" * 60)
for text, labels in sorted(texts.items(), key=lambda kv: kv[1][0].lower()):
    out.append("")
    out.append("-" * 60)
    out.append("Applies to: " + ", ".join(sorted(set(labels))))
    out.append("-" * 60)
    out.append(text)

# Bundled font license, not a crate.
with open(os.path.join(ROOT, "fonts", "OFL.txt"), encoding="utf-8") as f:
    ofl = f.read().strip()
out.append("")
out.append("-" * 60)
out.append("Applies to: Noto Sans JP (bundled font)")
out.append("-" * 60)
out.append(ofl)

# Ubuntu-Light.ttf, shipped inside the epaint_default_fonts crate.
out.append("")
out.append("-" * 60)
out.append("Applies to: Ubuntu-Light.ttf (eframe default font, via epaint_default_fonts)")
out.append("-" * 60)
out.append(UBUNTU_FONT_NOTICE)
out.append("")
out.append(UBUNTU_FONT_LICENCE)

path = os.path.join(ROOT, "THIRD_PARTY_LICENSES.txt")
with open(path, "w", encoding="utf-8", newline="\r\n") as f:
    f.write("\n".join(out) + "\n")
print(f"wrote {path}: {len(packages)} crates, {len(texts)} unique texts, "
      f"{len(missing)} without license file")
