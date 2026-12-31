#!/usr/bin/env python3
"""The JSON protocol, both ends against each other.

A misspelt command or an event nobody reads fails silently at run time only.
Every command of `core/src/protocol.rs` must be named on the C++ side and the
other way round, and every event of the core must be named by the bridge.
Exit 1 on a find. Usage: protocol.py [repo root]
"""
import pathlib
import re
import sys

# Known and accepted; an entry that no longer applies is a find as well.
UNREAD_EVENTS = {
    'send.queue': 'retry notice of the send queue, no page shows it yet',
}
# Dotted names in C++ that are neither command nor event.
OTHER_NAMES = {
    'application.name', 'application.process.id', 'media.role', 'im.received',
}
OTHER_PREFIXES = ('org.', 'x-', 'net.', 'com.')
# Compared with startsWith(), so a prefix rather than a name.
COMMAND_PREFIX_USE = re.compile(r'startsWith\(\s*QLatin1String\("([^"]+)"\)')
NAME = r'[a-z][A-Za-z]*(?:\.[A-Za-z]+)+'


def without_comments(text):
    return re.sub(r'(?m)^\s*//.*$', '', text)


def without_tests(text):
    """The part before the test module, which every core file keeps last."""
    return re.split(r'(?m)^#\[cfg\(test\)\]\nmod ', text)[0]


def core_commands(protocol):
    """Variant names only: a field's rename is indented deeper than four."""
    body = protocol[protocol.index('pub enum Command'):]
    body = body[:body.index('\n}\n')]
    return set(re.findall(r'(?m)^    #\[serde\(rename = "([^"]+)"', body))


def core_events(text):
    names = set(re.findall(r'\bevent\(\s*"([^"]+)"\s*,', text))
    # One of two names, and names handed through as an argument.
    for pair in re.findall(r'\bevent\(\s*if [^{]+\{ "([^"]+)" \} else \{ "([^"]+)" \}', text):
        names.update(pair)
    names.update(re.findall(r'"([a-z]+\.diff)"', text))
    return names


def cpp_names(texts):
    names, prefixes = set(), set()
    for text in texts:
        names.update(re.findall(r'"(' + NAME + r')"', text))
        prefixes.update(COMMAND_PREFIX_USE.findall(text))
        # `Prefix + QStringLiteral("list")` in the small modules.
        found = re.search(r'QString Prefix = QStringLiteral\("([^"]+)"\)', text)
        if found:
            for tail in re.findall(r'Prefix \+ QStringLiteral\("([^"]+)"\)', text):
                names.add(found.group(1) + tail)
    return names, prefixes


def main():
    root = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else '.')
    commands = core_commands((root / 'core/src/protocol.rs').read_text(encoding='utf-8'))
    core = [without_comments(without_tests(p.read_text(encoding='utf-8')))
            for p in sorted((root / 'core/src').rglob('*.rs'))]
    events = core_events('\n'.join(core))
    cpp = [without_comments(re.sub(r'(?m)^\s*#include.*$', '', p.read_text(encoding='utf-8')))
           for p in sorted((root / 'src').iterdir()) if p.suffix in ('.cpp', '.h')]
    names, prefixes = cpp_names(cpp)

    # Too few means the patterns above no longer fit the code, not a small protocol.
    finds = []
    if len(commands) < 150 or len(events) < 50 or len(names) < 200:
        finds.append('only %d commands, %d events, %d C++ names read: the patterns are out of date'
                     % (len(commands), len(events), len(names)))
    joined = '\n'.join(cpp)
    for name in sorted(commands - names):
        if '"%s"' % name in joined:     # a name without a dot, "logout"
            continue
        finds.append('command %s: in the core, never sent' % name)
    for name in sorted(events - names - set(UNREAD_EVENTS)):
        finds.append('event %s: sent by the core, read by nobody' % name)
    for name in sorted(set(UNREAD_EVENTS)):
        if name not in events or name in names:
            finds.append('event %s: listed as unread, but that is no longer so' % name)
    for name in sorted(names - commands - events - OTHER_NAMES - prefixes):
        if not name.startswith(OTHER_PREFIXES):
            finds.append('%s: named in C++, unknown to the core' % name)

    for find in finds:
        print('protocol: ' + find)
    print('protocol: %d commands, %d events, %d finds' % (len(commands), len(events), len(finds)))
    return 1 if finds else 0


if __name__ == '__main__':
    sys.exit(main())
