"""A small, forgiving reader of the mod's Java source: fields, static helper methods and their bodies, balanced
expressions. Enough to pull block/item/entity registration settings out of the registration classes; it is not a
Java parser, and anything it can't resolve is reported rather than guessed."""

import os
import re

IDENT = r"[A-Za-z_][A-Za-z0-9_]*"


def strip_comments(s):
    out = []
    i, n = 0, len(s)
    while i < n:
        c = s[i]
        if c == '"':
            j = i + 1
            while j < n and s[j] != '"':
                j += 2 if s[j] == "\\" else 1
            out.append(s[i:j + 1])
            i = j + 1
        elif c == "'":
            j = i + 1
            while j < n and s[j] != "'":
                j += 2 if s[j] == "\\" else 1
            out.append(s[i:j + 1])
            i = j + 1
        elif s.startswith("//", i):
            j = s.find("\n", i)
            i = n if j < 0 else j
        elif s.startswith("/*", i):
            j = s.find("*/", i + 2)
            out.append(" ")
            i = n if j < 0 else j + 2
        else:
            out.append(c)
            i += 1
    return "".join(out)


def matching(s, i):
    """Index of the bracket closing the one at s[i]."""
    pairs = {"(": ")", "[": "]", "{": "}"}
    depth = 0
    j = i
    in_str = False
    while j < len(s):
        c = s[j]
        if in_str:
            if c == "\\":
                j += 1
            elif c == '"':
                in_str = False
        elif c == '"':
            in_str = True
        elif c in pairs:
            depth += 1
        elif c in ")]}":
            depth -= 1
            if depth == 0:
                return j
        j += 1
    return len(s) - 1


def split_args(s):
    """Top-level comma split of an argument list (without the parentheses)."""
    args, depth, cur, in_str = [], 0, [], False
    i = 0
    while i < len(s):
        c = s[i]
        if in_str:
            cur.append(c)
            if c == "\\":
                cur.append(s[i + 1])
                i += 1
            elif c == '"':
                in_str = False
        elif c == '"':
            in_str = True
            cur.append(c)
        elif c in "([{<":
            depth += 1 if c != "<" or re.match(r"<[A-Z?]", s[i:i + 2]) else 0
            cur.append(c)
        elif c in ")]}>":
            if c != ">" or depth > 0:
                depth -= 1 if c != ">" else 0
            cur.append(c)
        elif c == "," and depth == 0:
            args.append("".join(cur).strip())
            cur = []
        else:
            cur.append(c)
        i += 1
    if "".join(cur).strip():
        args.append("".join(cur).strip())
    return args


def norm(s):
    return " ".join(s.split())


def end_of_statement(s, i):
    depth = 0
    j = i
    in_str = False
    while j < len(s):
        c = s[j]
        if in_str:
            if c == "\\":
                j += 1
            elif c == '"':
                in_str = False
        elif c == '"':
            in_str = True
        elif c in "([{":
            depth += 1
        elif c in ")]}":
            depth -= 1
            if depth < 0:
                return j
        elif c == ";" and depth == 0:
            return j
        j += 1
    return j


class Source:
    def __init__(self, root):
        self.files = {}  # class simple name -> stripped source
        self.paths = {}
        for dp, dn, fn in os.walk(root):
            dn.sort()
            for f in sorted(fn):
                if f.endswith(".java"):
                    p = os.path.join(dp, f)
                    with open(p, encoding="utf-8") as fh:
                        self.files[f[:-5]] = strip_comments(fh.read())
                    self.paths[f[:-5]] = p
        self.fields = {}   # FIELD -> [(cls, type, expr)]
        self.methods = {}  # name -> [(cls, params, body)]
        for cls, s in self.files.items():
            for m in re.finditer(r"static\s+(?:final\s+)?([\w.<>?, \[\]]+?)\s+([A-Z][A-Z0-9_]*)\s*=", s):
                j = end_of_statement(s, m.end())
                self.fields.setdefault(m.group(2), []).append((cls, m.group(1).strip(), norm(s[m.end():j])))
            # Blank `static Item X;` fields assigned later: `X = expr;`
            for m in re.finditer(r"(?m)^\s*([A-Z][A-Z0-9_]*)\s*=\s*(?!=)", s):
                j = end_of_statement(s, m.end())
                self.fields.setdefault(m.group(1), []).append((cls, "?", norm(s[m.end():j])))
            for m in re.finditer(r"static\s+(?:final\s+)?(?:<[^>]*>\s*)?([\w.<>?, \[\]]+?)\s+(" + IDENT + r")\s*\(([^()]*)\)\s*(?:throws [\w., ]+)?\{", s):
                body_start = m.end() - 1
                body = s[body_start + 1:matching(s, body_start)]
                params = [p.split()[-1] for p in split_args(m.group(3)) if p.strip()]
                self.methods.setdefault(m.group(2), []).append((cls, params, body))

    def field(self, name, prefer=None):
        hits = self.fields.get(name, [])
        for h in hits:
            if h[0] == prefer:
                return h
        return hits[0] if hits else None

    def method_return(self, name, prefer=None):
        hits = self.methods.get(name, [])
        hit = None
        ranked = sorted(hits, key=lambda h: (h[0] != prefer, "new " not in h[2] and "Settings" not in h[2]))
        hit = ranked[0] if ranked else None
        if not hit:
            return None
        cls, params, body = hit
        m = re.search(r"\breturn\b", body)
        if not m:
            # `X x = new X(...); ...; return x;` -> the constructor.
            m2 = re.search(r"=\s*(new\s+\w+\()", body)
            if not m2:
                return None
            j = end_of_statement(body, m2.start(1))
            return cls, params, norm(body[m2.start(1):j])
        j = end_of_statement(body, m.end())
        ret = norm(body[m.end():j])
        if re.fullmatch(IDENT, ret):
            m2 = re.search(r"\b" + ret + r"\s*=\s*", body)
            if m2:
                j2 = end_of_statement(body, m2.end())
                ret = norm(body[m2.end():j2])
        return cls, params, ret

    def inline_call(self, expr, prefer=None, depth=0):
        """Replaces helper calls `name(args)` by their return expressions (one level per pass, params substituted)."""
        if depth > 4:
            return expr
        out = expr
        for m in list(re.finditer(r"(?<![\w.])(?:[A-Z]\w*\.)?([a-z]\w*)\s*\(", expr)):
            name = m.group(1)
            if name in ("new", "of", "copyOf", "strength", "luminance", "sounds", "if", "switch", "id"):
                continue
            r = self.method_return(name, prefer)
            if not r:
                continue
            cls, params, ret = r
            if "Settings" not in ret and "new " not in ret:
                continue
            open_i = m.end() - 1
            close = matching(expr, open_i)
            args = split_args(expr[open_i + 1:close])
            body = ret
            for p, a in zip(params, args):
                body = re.sub(r"\b" + re.escape(p) + r"\b", a.replace("\\", "\\\\"), body)
            body = self.inline_call(body, cls, depth + 1)
            out = out.replace(expr[m.start():close + 1], body, 1)
        return out
