"""Unfolds each method that calls itself at each call a case names, and at the calls that unfolding names."""
import re

DEPTH = 4
TOKEN = re.compile(r'\s+|;[^\n]*|"(?:[^"]|"")*"|\|[^|]*\||[()]|[^\s()|";]+')


def parse(text):
    stack = [[]]
    for token in TOKEN.findall(text):
        if token.isspace() or token.startswith(";"):
            continue
        if token == "(":
            stack.append([])
        elif token == ")":
            done = stack.pop()
            stack[-1].append(tuple(done))
        else:
            stack[-1].append(token)
    return stack[0]


def show(term):
    if isinstance(term, str):
        return term
    return "(" + " ".join(map(show, term)) + ")"


def inline(term, scope, defines):
    """`term` with each let, match and definition that does not recurse written out."""
    if isinstance(term, str):
        if term in scope:
            return scope[term]
        if term in defines and not defines[term][0]:
            return inline(defines[term][1], {}, defines)
        return term
    if not term:
        return term
    head = term[0]
    if head == "let":
        inner = dict(scope)
        inner.update({name: inline(value, scope, defines) for name, value in term[1]})
        return inline(term[2], inner, defines)
    if head == "match":
        subject = inline(term[1], scope, defines)
        (ok, then), (_, otherwise) = term[2]
        inner = dict(scope)
        inner[ok[1]] = ("got", subject)
        return ("ite", (("_", "is", "ok"), subject), inline(then, inner, defines),
                inline(otherwise, scope, defines))
    if head in ("as", "_"):
        return term
    parts = tuple(inline(part, scope, defines) for part in term)
    if isinstance(head, str) and head in defines and head not in scope:
        params, body = defines[head]
        return inline(body, dict(zip(params, parts[1:])), defines)
    return parts


def calls(term, recursive, found, seen):
    if isinstance(term, str) or id(term) in seen:
        return
    seen.add(id(term))
    for part in term:
        calls(part, recursive, found, seen)
    if term and isinstance(term[0], str) and term[0] in recursive:
        found[term] = None


def unfold(text):
    commands = parse(text)
    recursive = {c[1]: c for c in commands if c[0] == "define-fun-rec"}
    if not recursive:
        return text
    defines = {c[1]: (tuple(p[0] for p in c[2]), c[4]) for c in commands if c[0] == "define-fun"}
    constants = {c[1] for c in commands if c[0] == "declare-const"}
    constants |= {d[1] for c in commands if c[0] == "push" for d in [c] if d[0] == "declare-const"}
    named = []
    for command in commands:
        found = {}
        if command[0] == "assert":
            calls(inline(command[1], {}, defines), recursive, found, set())
        named.append(found)
    open_ones = {call[0] for found in named for call in found if mentions(call[1:], constants)}
    out = []
    for command, found in zip(commands, named):
        if command[0] == "define-fun-rec" and command[1] in open_ones:
            _, name, params, sort, body = command
            out.append(("declare-fun", name, tuple(p[1] for p in params), sort))
            out.append(("define-fun", symbol(name), params, sort, body))
            continue
        pending, done = [c for c in found if c[0] in open_ones], set()
        for _ in range(DEPTH):
            deeper = {}
            for call in pending:
                if call in done:
                    continue
                done.add(call)
                out.append(("assert", ("=", call, (symbol(call[0]),) + call[1:])))
                params, body = recursive[call[0]][2], recursive[call[0]][4]
                calls(inline(body, {p[0]: a for p, a in zip(params, call[1:])}, defines), open_ones, deeper, set())
            pending = list(deeper)
        out.append(command)
    return "\n".join(map(show, out)) + "\n"


def mentions(term, constants):
    if isinstance(term, str):
        return term in constants
    return any(mentions(part, constants) for part in term)


def symbol(name):
    return name[:-1] + "!step|" if name.endswith("|") else name + "!step"
