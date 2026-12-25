"""Packs the public domain table from iptoasn.com (PDDL) into crates/core/src/companies.bin.

Usage: python -I tools/pack_companies.py ip2asn-combined.tsv.gz
The table is only read as data. Lines that make no sense stop the run.
File: "ALEFCO1\\n", then four counts (u32): places of version 4, of version 6, owners, bytes
of names. Then the starts of version 4 (u32), their owners (u24), the starts of version 6
(first 48 bits), their owners (u24), where each owner's text begins (u24), and the texts:
two letters for the country, then the name. All little-endian."""
import collections, gzip, ipaddress, pathlib, re, struct, sys

ENDINGS = r"(?:incorporated|inc|llc|l\.l\.c|ltd|limited|corporation|corp|co|gmbh|ag|ab|as|a/s|oy|oyj|bv|b\.v|nv|n\.v|sa|s\.a|sas|s\.a\.s|srl|s\.r\.l|spa|s\.p\.a|plc|pty|pte|pvt|kg|ltda|s/a|llp|lp|kk|k\.k)"

SHORT = {"amazon.com": "Amazon", "amazon technologies": "Amazon", "amazon data services": "Amazon", "akamai": "Akamai",
         "meta platforms": "Meta", "facebook": "Meta", "netflix": "Netflix", "google": "Google", "youtube": "Google",
         "microsoft": "Microsoft", "apple inc": "Apple", "riot games": "Riot Games", "valve corporation": "Valve",
         "valve networks": "Valve", "fastly": "Fastly", "cloudflare": "Cloudflare", "spotify": "Spotify",
         "blizzard entertainment": "Blizzard", "twitch": "Twitch"}


def tidy(text):
    """'CLOUDFLARENET - Cloudflare, Inc.' is 'Cloudflare'."""
    text = re.sub(r"[^\x20-\x7e\u00a0-\u024f]", "", text).strip()
    if " - " in text:
        text = text.split(" - ", 1)[1]
    else:
        # The first word is the network's own short name, if it looks like one.
        first, _, rest = text.partition(" ")
        if rest and (first.isupper() or re.search(r"[-_0-9]|(?i:as)$", first)):
            text = rest
    text = text.strip(" -,\"'")
    for _ in range(3):
        shorter = re.sub(rf"[\s,]+{ENDINGS}\.?$", "", text, flags=re.I).strip(" ,-")
        if len(shorter) < 2 or shorter == text:
            break
        text = shorter
    words = text.split()
    if len(words) > 1 and words[0].lower() == words[1].lower():
        text = " ".join(words[1:])
    # The best known ones under the name that people know.
    for known, plain in SHORT.items():
        if text.lower().startswith(known):
            return plain
    return text[:40].strip()


places = {4: [], 6: []}
lines = 0
with gzip.open(sys.argv[1], "rt", encoding="utf-8", errors="replace") as table:
    for line in table:
        lines += 1
        assert lines < 5_000_000 and len(line) < 2_000
        first, last, number, land, name = line.rstrip("\n").split("\t")
        first, last = ipaddress.ip_address(first), ipaddress.ip_address(last)
        assert first.version == last.version and first <= last
        owner = ("", "")
        if number != "0":
            owner = (land if re.fullmatch("[A-Z]{2}", land) else "", tidy(name))
        places[first.version].append((int(first), int(last), owner if owner[1] else ("", "")))


def merge(rows, cut, bits):
    """Starts only: each place goes on until the next one. Gaps belong to nobody."""
    out, end = [(0, ("", ""))], 0
    for first, last, owner in sorted(rows):
        first, last = first >> cut, last >> cut
        if first > end:
            out.append((end, ("", "")))
        # Inside one /48 the first owner counts.
        first = max(first, end)
        if last >= first:
            out.append((first, owner))
            end = last + 1
    if end < 1 << bits:
        out.append((end, ("", "")))
    tidy = []
    for start, owner in out:
        if tidy and tidy[-1][0] == start:
            tidy.pop()
        if not tidy or tidy[-1][1] != owner:
            tidy.append((start, owner))
    return tidy


v4, v6 = merge(places[4], 0, 32), merge(places[6], 80, 48)
used = collections.Counter(owner for _, owner in v4 + v6)
used.pop(("", ""), None)
owners = [("", "")] + [owner for owner, _ in used.most_common()]
number = {owner: i for i, owner in enumerate(owners)}
texts, begins = bytearray(), []
for land, name in owners:
    begins.append(len(texts))
    texts += ((land or "  ") + name).encode()
begins.append(len(texts))
assert len(owners) < 1 << 24 and len(texts) < 1 << 24
three = lambda n: n.to_bytes(3, "little")
packed = b"ALEFCO1\n" + struct.pack("<4I", len(v4), len(v6), len(owners), len(texts))
packed += b"".join(struct.pack("<I", start) for start, _ in v4) + b"".join(three(number[o]) for _, o in v4)
packed += b"".join(start.to_bytes(6, "little") for start, _ in v6) + b"".join(three(number[o]) for _, o in v6)
packed += b"".join(map(three, begins)) + texts
out = pathlib.Path(__file__).resolve().parent.parent / "crates/core/src/companies.bin"
out.write_bytes(packed)
print(f"{lines} lines; {len(v4)} + {len(v6)} places, {len(owners)} owners, {len(texts)} bytes of names; {len(packed)} bytes")
