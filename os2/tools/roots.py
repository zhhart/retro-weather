"""Writes src/roots.c: the certificate authorities the weather services use, or
may move to, taken from the Mozilla list that Debian and Ubuntu install."""
import base64
import glob
import os
import re

KEEP = re.compile(r"ISRG|DigiCert_(Global|TLS|Trusted)|GTS|Amazon|Starfield|USERTrust|"
                  r"GlobalSign|Sectigo|SSL\.com|Go_Daddy")
here = os.path.dirname(os.path.abspath(__file__))
names, ders = [], []
for f in sorted(glob.glob("/usr/share/ca-certificates/mozilla/*.crt")):
    name = os.path.basename(f)
    if not KEEP.search(name):
        continue
    body = re.search("-----BEGIN CERTIFICATE-----(.*?)-----END", open(f).read(), re.S).group(1)
    names.append(name[:-4])
    ders.append(base64.b64decode(body))
with open(os.path.join(here, "..", "src", "roots.c"), "w") as out:
    out.write("/* Written by tools/roots.py: root certificates from the Mozilla list. */\n")
    out.write("const unsigned int roots_count = %d;\n" % len(ders))
    out.write("const unsigned int roots_len[] = {\n")
    for n, d in zip(names, ders):
        out.write("    %d, /* %s */\n" % (len(d), n))
    out.write("};\nconst unsigned char roots_der[] = {\n")
    data = b"".join(ders)
    for i in range(0, len(data), 20):
        out.write("    " + "".join("%d," % b for b in data[i:i + 20]) + "\n")
    out.write("};\n")
print(len(ders), "certificates,", sum(map(len, ders)), "bytes")
