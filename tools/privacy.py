"""Local, fail-closed release checks for XiaoLong. Python 3.11+, no network for checks."""
import argparse
from contextlib import contextmanager
from hashlib import sha256
import io
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import stat
import subprocess as sp
import sys
import unicodedata
from zipfile import ZipFile, ZIP_DEFLATED, ZIP_STORED

MIB = 1024 * 1024
PROGRAMS = ('xiaolong.exe', 'start-together.exe', 'pet-hook.exe', 'pet-setup.exe')
DOCS = ('使用说明.txt', 'GUIDE.en.txt', 'LICENSE', 'ARTWORK.md',
        'LICENSE-ART-CC-BY-4.0.txt', 'THIRD-PARTY-NOTICES.txt')
SUMS = 'SHA256SUMS.txt'
GIT = ['git', '--no-replace-objects']
MEDIA = re.compile(r'(?:assets/[\w-]+\.png|docs/media/[\w-]+\.(?:png|gif))')
TEXT = re.compile(r'(?:\.gitattributes|\.gitignore|LICENSE|Cargo\.(?:toml|lock)|build\.rs|构建\.ps1|'
                  r'[\w.-]+\.(?:txt|md)|(?:src|tools|docs)/(?:[\w.-]+/)*[\w.-]+\.(?:rs|md|py|ps1|txt))')
BANNED_PATH = re.compile(r'(?i)(?:^|/)(?:\.{1,2}|\.env[^/]*|\.codex|\.git|data|_drafts|target|'
                         r'(?:auth|hooks|bridge\.json|xiaolong\.settings|session_index|rollout-|codex-clipboard|'
                         r'screenshot|credentials|id_rsa|data-dir|屏幕截图|微信截图)[^/]*)($|/)')
CHECKS = {
    'credential': r'(?i)(?:sk-(?:proj-|svcacct-)?[a-z0-9_-]{18,}|gh[oprsu]_[a-z0-9]{20,}|'
                  r'github_pat_[a-z0-9_]{20,}|AKIA[A-Z0-9]{16}|AIza[\w-]{32,}|xox[baprs]-[\w-]{12,}|'
                  r'eyJ[\w-]{8,}\.[\w-]{5,}\.[\w-]{5,}|-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----|'
                  r'://[^/\s:@]+:[^/\s@]+@|\bbearer\s+[\w.~+/=-]{8,}|'
                  r'(?:[?&](?:access_token|token|signature|sig|key)=|(?:password|passwd|api[_-]?key|'
                  r'access[_-]?token|refresh[_-]?token|client[_-]?secret|authorization|cookie|'
                  r'github_token|auth_token|secret_key|token)["\x27]?\s*[:=]\s*["\x27])[^"\'\s,;]{5,})',
    'literal-secret': r'(?im)^\s*(?:export\s+)?(?:password|api[_-]?key|access[_-]?token|token|'
                      r'github_token|client_secret|private_key|secret|authorization|cookie)\s*=\s*[\w./+~-]{6,}\s*$',
    'user-path': r'(?i)(?:[a-z]:[\\/]+(?:users|documents and settings)[\\/]+(?!demo[\\/])|'
                 r'/(?:home|Users)/[\w.-]+/|\\\\[^\\\s]+\\(?:users|home)\\|codex[-]clipboard-)',
    'personal-email': r'(?i)[a-z0-9._%+-]+@(?!users\.noreply\.github\.com\b)[a-z0-9.-]+\.[a-z]{2,}',
    'personal-number': r'(?<!\d)(?:1[3-9]\d{9}|[1-9]\d{16}[\dX])(?!\d)',
    'private-log': r'(?i)(?:"(?:session_id|thread_id|turn_id|root_turn_id)"\s*:\s*"[a-f0-9-]{24,}"|'
                   r'rollout-\d{4}-\d\d-\d\dT[\d-]+-[a-f\d-]{36}\.jsonl|'
                   r'data:[\w.+/-]+;base64,|[a-z0-9+/]{300,}={0,2})',
}
RULES = [(key, re.compile(value)) for key, value in CHECKS.items()]
CLEAN_META = re.compile(r'^[^\r\n<>]+ <[a-zA-Z0-9+_.-]+@users\.noreply\.github\.com> \d+ [+-]\d{4}$')


class Blocked(Exception):
    pass


def require(ok, category):
    if not ok:
        raise Blocked(category)


def digest(data):
    return sha256(data).hexdigest()


def git(*args):
    return sp.run([*GIT, *args], stdout=sp.PIPE, stderr=sp.DEVNULL,
                  stdin=sp.DEVNULL, check=True).stdout


def root_path():
    return Path(git('rev-parse', '--show-toplevel').decode().strip())


def state_path():
    return Path(git('rev-parse', '--path-format=absolute', '--git-common-dir').decode().strip()) / 'xiaolong-privacy'


def limited(path, limit):
    info = path.lstat()
    require(stat.S_ISREG(info.st_mode) and not getattr(info, 'st_file_attributes', 0) & 1024
            and info.st_size <= limit, 'unsafe-or-large-file')
    data = path.read_bytes()
    require(len(data) == info.st_size, 'file-changed')
    return data


def oid(ref):
    value = git('rev-parse', '--verify', '--end-of-options', ref).decode().strip()
    require(re.fullmatch('[0-9a-f]{40}', value), 'revision')
    return value


@contextmanager
def objects():
    with sp.Popen([*GIT, 'cat-file', '--batch'], stdin=sp.PIPE, stdout=sp.PIPE,
                  stderr=sp.DEVNULL) as proc:
        def read(key, limit=16*MIB):
            require(re.fullmatch('[0-9a-f]{40}', key), 'object-id')
            proc.stdin.write(key.encode() + b'\n')
            proc.stdin.flush()
            name, kind, size = proc.stdout.readline().split()
            require(name.decode() == key and 0 <= int(size) <= limit, 'object-size')
            data = proc.stdout.read(int(size))
            require(len(data) == int(size) and proc.stdout.read(1) == b'\n', 'object-read')
            return kind.decode(), data
        try:
            yield read
        finally:
            proc.stdin.close()
            proc.stdout.close()


def files(commit):
    for record in git('ls-tree', '-rz', commit).split(b'\0'):
        if record:
            head, name = record.split(b'\t', 1)
            mode, kind, key = head.split()
            require(mode in (b'100644', b'100755') and kind == b'blob', 'link-or-submodule')
            yield name.decode(), key.decode()


def checked_name(name):
    require(not BANNED_PATH.search(name) and (MEDIA.fullmatch(name) or TEXT.fullmatch(name)),
            'private-or-unexpected-file')


def check_text(text, where, policy):
    text = unicodedata.normalize('NFKC', text)
    require('\0' not in text and not re.search(r'[\u200b-\u200f\u202a-\u202e\u2066-\u2069]', text),
            'binary-or-hidden-text')
    folded = text.casefold().replace('\\', '/')
    for numeric in re.findall(r'(?<!\d)\d(?:[,_]?\d){5,}(?!\d)', text):
        require(digest(numeric.replace(',', '').replace('_', '').encode()) not in policy.get('numbers', []),
                'local-private-number')
    for phrase in policy['deny']:
        require(phrase.casefold().replace('\\', '/') not in folded, 'local-private-marker')
    for category, rule in RULES:
        for match in rule.finditer(text):
            # The title-filter unit test uses a dummy address. License credits
            # are pinned by file digest at enrollment, never by file name alone.
            if category == 'personal-email' and (
                (where == 'src/bridge/rollout.rs' and match[0] == 'a' + '@b.com') or
                (where == 'THIRD-PARTY-NOTICES.txt' and digest(text.encode()) in policy['credits'])
            ):
                continue
            line = text.count('\n', 0, match.start()) + 1
            raise Blocked(f'{category} (line {line})')


def check_media(name, data, policy):
    require(digest(data) in policy['media'].get(name, []), 'image-needs-review')
    if name.endswith('.gif'):
        require(data.startswith((b'GIF87a', b'GIF89a')) and data.endswith(b';'), 'gif-format')
        return
    require(data.startswith(b'\x89PNG\r\n\x1a\n'), 'png-format')
    pos = 8
    while pos + 12 <= len(data):
        kind = data[pos+4:pos+8]
        require(kind not in (b'tEXt', b'zTXt', b'iTXt', b'eXIf', b'tIME'), 'png-metadata')
        pos += 12 + int.from_bytes(data[pos:pos+4], 'big')
        if kind == b'IEND':
            require(pos == len(data), 'png-trailer')
            return
    raise Blocked('png-truncated')


def metadata(raw, kind, policy):
    head, body = raw.decode().split('\n\n', 1)
    fields = ('tagger',) if kind == 'tag' else ('author', 'committer')
    for field in fields:
        lines = [l.split(' ', 1)[1] for l in head.splitlines() if l.startswith(field + ' ')]
        require(len(lines) == 1 and CLEAN_META.fullmatch(lines[0]), 'use-github-noreply')
        check_text(lines[0].split(' <')[0], 'identity', policy)
    check_text(body, 'message', policy)
    if kind == 'tag':
        check_text(head.split('\ntag ', 1)[1].splitlines()[0], 'tag', policy)


def audit(revisions, policy):
    require(git('rev-parse', '--is-shallow-repository').strip() == b'false', 'shallow-repository')
    tips, seen, names = set(), set(), set()
    with objects() as read:
        for key in revisions:
            kind, data = read(key, MIB)
            if kind == 'tag':
                metadata(data, kind, policy)
                require(data.startswith(b'object ') and b'\ntype commit\n' in data, 'tag-target')
                key = data.splitlines()[0][7:].decode()
            else:
                require(kind == 'commit', 'non-commit-ref')
            tips.add(key)
        commits = git('rev-list', *sorted(tips)).decode().splitlines()
        require(commits, 'empty-history')
        for commit in commits:
            kind, raw = read(commit, MIB)
            metadata(raw, kind, policy)
            for name, key in files(commit):
                if (name, key) in seen:
                    continue
                try:
                    checked_name(name)
                    check_text(name, 'filename', policy)
                    image = MEDIA.fullmatch(name)
                    _, data = read(key, 16*MIB if image else 2*MIB)
                    if image:
                        check_media(name, data, policy)
                        names.add(key)
                    else:
                        check_text(data.decode('utf-8-sig'), name, policy)
                except Blocked as reason:
                    raise Blocked(f'{reason} / commit {commit[:9]} / blob {key[:9]}') from None
                seen.add((name, key))
    print(f'Privacy OK / commits {len(commits)} / files {len(seen)} / media {len(names)}')
    return tips



def binary(data, policy):
    require(data.startswith(b'MZ') and len(data) > 64, 'program-format')
    off = int.from_bytes(data[60:64], 'little')
    require(data[off:off+6] == b'PE\0\0\x64\x86', 'not-windows-x64')
    # The title filter compiles adjacent credential prefixes into the executable.
    # One public signing certificate in the art also contains an issuer mailbox.
    issuer = b'\x06\x09\x2a\x86\x48\x86\xf7\x0d\x01\x09\x01\x16\x0b'
    for item in re.finditer(re.escape(issuer) + rb'(.{11})', data):
        if digest(item[1]) == '864886422484e13ce2a6c684dec9701d102aab7afdb4a42668a3938165d89442':
            data = data.replace(item[0], b'\0')
    data = data.replace(b'sk-' b'ghp_' b'github_pat_' b'bearer', b'')
    lower = data.lower().replace(b'\\', b'/')
    for enc in ('utf-8', 'utf-16le'):
        for marker in policy['deny']:
            require(marker.lower().replace('\\', '/').encode(enc) not in lower, 'program-local-marker')
    for pattern, encoding in [(rb'[\x20-\x7e]{6,}', 'ascii'), (rb'(?:[\x20-\x7e]\x00){6,}', 'utf-16le')]:
        text = '\n'.join(m[0].decode(encoding) for m in re.finditer(pattern, data))
        for number in re.findall(r'(?<!\d)\d(?:[,_]?\d){5,}(?!\d)', text):
            require(digest(number.replace(',', '').replace('_', '').encode()) not in policy.get('numbers', []),
                    'program-private-number')
        for category, rule in RULES[:4]:
            require(not rule.search(text), 'program-' + category)


def version(commit):
    data = git('show', commit + ':Cargo.toml').decode()
    return re.search(r'(?m)^version = "(\d+\.\d+\.\d+)"$', data)[1]


def package_name(v):
    return f'xiaolong-codex-pet-v{v}-windows-x64.zip'


def documents(commit):
    return {name: git('show', commit + ':' + name) for name in DOCS}


def checksums(entries):
    return ''.join(f'{digest(data)}  {name}\n' for name, data in entries.items()).encode()


def check_zip(raw, commit, policy):
    expected = documents(commit)
    allowed = set((*PROGRAMS, *DOCS, SUMS))
    require(raw.startswith(b'PK\x03\x04') and raw[-22:-18] == b'PK\x05\x06', 'archive-envelope')
    with ZipFile(io.BytesIO(raw)) as z:
        require(not z.comment and len(z.infolist()) == len(allowed)
                and {f.orig_filename for f in z.infolist()} == allowed, 'archive-members')
        pos, unpacked = 0, {}
        for f in sorted(z.infolist(), key=lambda f: f.header_offset):
            n = f.filename
            require(not f.comment and not f.extra and f.flag_bits in (0, 2048)
                    and f.compress_type in (ZIP_DEFLATED, ZIP_STORED)
                    and stat.S_IFMT(f.external_attr >> 16) in (0, stat.S_IFREG)
                    and f.file_size <= (32 if n in PROGRAMS else 2)*MIB, 'archive-metadata')
            require(f.header_offset == pos and raw[pos+28:pos+30] == b'\0\0', 'archive-hidden-data')
            pos += 30 + len(n.encode()) + f.compress_size
            unpacked[n] = z.read(f)
        require(pos == z.start_dir, 'archive-hidden-data')
    manifest = unpacked.pop(SUMS).decode('utf-8-sig').splitlines()
    require(sorted(manifest) == sorted(checksums(unpacked).decode().splitlines()), 'archive-hashes')
    for name, data in expected.items():
        require(unpacked[name] == data, 'archive-document')
        check_text(data.decode('utf-8-sig'), name, policy)
    for name in PROGRAMS:
        binary(unpacked[name], policy)
    print('Privacy OK / Windows ZIP / SHA-256 ' + digest(raw))


def package(commit, policy, binaries, dest):
    require(dest.name == package_name(version(commit)), 'package-name')
    items = {name: limited(binaries / name, 32*MIB) for name in PROGRAMS}
    items.update(documents(commit))
    items[SUMS] = checksums(items)
    stream = io.BytesIO()
    with ZipFile(stream, 'w', compression=ZIP_DEFLATED) as z:
        for name, value in items.items():
            z.writestr(name, value)
    raw = stream.getvalue()
    check_zip(raw, commit, policy)
    with dest.open('xb') as out:
        out.write(raw)
    require(digest(limited(dest, 64*MIB)) == digest(raw), 'archive-changed')
    mark_verified(raw)


def review_package(path, commit, policy):
    require(path.name == package_name(version(commit)), 'package-name')
    raw = limited(path, 64*MIB)
    check_zip(raw, commit, policy)
    require((state_path()/'verified'/digest(raw)).is_file(), 'not-packaged-by-guard')
    return raw


def mark_verified(raw):
    records = state_path()/'verified'
    records.mkdir(exist_ok=True)
    (records/digest(raw)).touch(exist_ok=True)


def push(lines, policy):
    updates = []
    for line in lines:
        local, value, target, old = line.split()
        if value == '0'*40:
            continue
        require(re.fullmatch('[0-9a-f]{40}', value) and target.startswith(('refs/heads/', 'refs/tags/')),
                'ref-type')
        check_text(target, 'ref', policy)
        updates.append((value, target))
    if not updates:
        return
    audit({key for key, _ in updates}, policy)
    checked = set()
    for key, target in updates:
        tip = oid(key + '^{commit}')
        v = version(tip)
        tag = target.startswith('refs/tags/v')
        require(not tag or target == 'refs/tags/v' + v, 'tag-version')
        root = root_path()
        candidates = [dir_ / package_name(v) for dir_ in (root.parent, root / 'dist', root)]
        packages = [p for p in candidates if p.exists() or p.is_symlink()]
        require(not tag or packages, 'release-zip-required')
        for path in packages:
            if (tip, path) not in checked:
                review_package(path, tip, policy)
                checked.add((tip, path))


def upload(path, policy):
    # This is the only command that may send a release asset. Never replace an existing one.
    commit = oid('HEAD')
    tag = 'v' + version(commit)
    tagged = oid('refs/tags/' + tag)
    require(oid(tagged + '^{commit}') == commit, 'checkout-the-release-tag')
    audit([tagged], policy)
    raw = review_package(path, commit, policy)
    remote = git('remote', 'get-url', '--push', 'origin').decode().strip()
    match = re.fullmatch(r'https://github.com/([w.-]+/xiaolong-codex-pet)(?:.git)?', remote)
    require(match, 'unexpected-release-repository')
    gh = shutil.which('gh')
    require(gh and Path(gh).resolve().parent != Path.cwd(), 'github-cli-required')
    require(digest(limited(path, 64*MIB)) == digest(raw), 'archive-changed')
    sp.run([gh, 'release', 'upload', tag, str(path.absolute()), '--repo', 'github.com/' + match[1]],
           check=True, stdout=sp.DEVNULL, stderr=sp.DEVNULL)


def install(anchor, approved_zip=None):
    # Keep executable policy outside the checkout. A branch cannot approve its own pictures.
    require(re.fullmatch('[0-9a-f]{40}', anchor) and oid(anchor + '^{commit}') == anchor, 'reviewed-commit-required')
    state = state_path()
    hook = state.parent / 'hooks' / 'pre-push'
    require(sp.run([*GIT, 'config', '--get-regexp', r'^alias\.(pet-check|pet-package|pet-upload)$'],
                   capture_output=True).returncode == 1, 'existing-alias')
    configured = sp.run([*GIT, 'config', '--get', 'core.hooksPath'], capture_output=True)
    require(configured.returncode == 1 and not state.exists() and not hook.exists(), 'existing-hook-or-policy')
    policy = {'deny': [], 'credits': [], 'media': {}}
    seen = set()
    with objects() as read:
        for c in git('rev-list', anchor).decode().splitlines():
            for name, key in files(c):
                if (name, key) in seen:
                    continue
                seen.add((name, key))
                if MEDIA.fullmatch(name):
                    _, data = read(key)
                    policy['media'].setdefault(name, []).append(digest(data))
                elif name == 'THIRD-PARTY-NOTICES.txt':
                    _, data = read(key)
                    credit = unicodedata.normalize('NFKC', data.decode('utf-8-sig'))
                    policy['credits'].append(digest(credit.encode()))
    audit([anchor], policy)
    if approved_zip:
        require(approved_zip.name == package_name(version(anchor)), 'package-name')
        raw = limited(approved_zip, 64*MIB)
        check_zip(raw, anchor, policy)
    state.mkdir()
    if approved_zip:
        mark_verified(raw)
    program = state / 'privacy.py'
    program.write_bytes(Path(__file__).read_bytes())
    (state/'rules.json').write_text(json.dumps(policy, indent=2), encoding='utf-8')
    python = shlex.quote(Path(sys.executable).as_posix())
    hook.parent.mkdir(exist_ok=True)
    with hook.open('x', encoding='utf-8', newline='\n') as out:
        out.write(f'#!/bin/sh\nexec {python} -I -B -X utf8 {shlex.quote(program.as_posix())} pre-push\n')
    hook.chmod(0o755)
    # Local aliases use the same trusted copy even when switching branches.
    call = f'!{python} -I -B -X utf8 {shlex.quote(program.as_posix())}'
    for alias, operation in [('pet-check', 'check'), ('pet-package', 'package'), ('pet-upload', 'upload')]:
        git('config', '--local', 'alias.' + alias, call + ' ' + operation)
    print('Local pre-push enabled')


def main():
    parser = argparse.ArgumentParser()
    commands = parser.add_subparsers(required=True, dest='cmd')
    setup = commands.add_parser('install')
    setup.add_argument('reviewed_commit')
    setup.add_argument('--reviewed-zip', type=Path)
    commands.add_parser('pre-push')
    commands.add_parser('upload').add_argument('zip', type=Path)
    check = commands.add_parser('check')
    check.add_argument('--zip', type=Path)
    check.add_argument('--ref', default='HEAD')
    pack = commands.add_parser('package')
    pack.add_argument('binaries', type=Path)
    pack.add_argument('dest', type=Path)
    args = parser.parse_args()
    if args.cmd == 'install':
        install(args.reviewed_commit, args.reviewed_zip)
        return
    policy = json.loads(limited(state_path()/'rules.json', MIB).decode('utf-8-sig'))
    if args.cmd == 'pre-push':
        push(sys.stdin, policy)
        return
    if args.cmd == 'upload':
        upload(args.zip, policy)
        return
    key = oid(getattr(args, 'ref', 'HEAD'))
    commit, = audit([key], policy)
    if args.cmd == 'package':
        require(not git('status', '--porcelain', '--untracked-files=no'), 'uncommitted-source')
        package(commit, policy, args.binaries, args.dest)
    elif args.zip:
        review_package(args.zip, commit, policy)


if __name__ == '__main__':
    try:
        main()
    except Exception as error:
        # Never print matching text, file paths, Git stderr, or archive member names.
        reason = str(error) if isinstance(error, Blocked) else type(error).__name__
        print('Privacy BLOCK / ' + reason, file=sys.stderr)
        sys.exit(1)
