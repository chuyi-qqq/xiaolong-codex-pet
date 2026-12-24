"""Offline tests. No credentials, working-copy edits or network calls."""
import io
import unittest
from unittest.mock import patch
from zipfile import ZipFile

import privacy as p


def synthetic_pe():
    result = bytearray(128)
    result[:2] = b'MZ'
    result[60] = 64
    result[64:70] = b'PE\0\0\x64\x86'
    return bytes(result)


def archive(extra=None, comment=b'', corrupt=False):
    entries = {name: synthetic_pe() for name in p.PROGRAMS}
    entries.update({name: b'document' for name in p.DOCS})
    entries.update(extra or {})
    entries[p.SUMS] = b'' if corrupt else p.checksums(entries)
    out = io.BytesIO()
    with ZipFile(out, 'w') as z:
        z.comment = comment
        for name, value in entries.items():
            z.writestr(name, value)
    return out.getvalue()


class PrivacyTests(unittest.TestCase):
    def setUp(self):
        self.policy = {'deny': ['fictional_label'], 'media': {},
                       'numbers': [p.digest(b'95001234')], 'credits': []}
        self.address = 'demo' + '@' + 'example.invalid'
        self.key = 'gh' + 'p_' + 'x' * 30

    def test_redaction(self):
        for text in [self.address, self.key, 'token=' + 'x'*20, 'C:/' + 'Users/' + 'example/',
                     'fictional_label', '95,001,234', '95_001_234', 'a\0b']:
            with self.subTest(length=len(text)), self.assertRaises(p.Blocked) as error:
                p.check_text(text, 'README.md', self.policy)
            self.assertNotIn(text, str(error.exception))

    def test_filenames(self):
        for name in ('data/info.md', '.env', 'docs/../test.md', 'tokens.jsonl',
                     'tools/keys.pem', 'docs/trace.zip', '.codex/auth.json', 'unknown.exe'):
            with self.assertRaises(p.Blocked):
                p.checked_name(name)

    def test_image_must_match_path_and_digest(self):
        name = 'docs/media/preview.png'
        png = b'\x89PNG\r\n\x1a\n' + bytes(4) + b'IEND' + bytes(4)
        self.policy['media'][name] = [p.digest(png)]
        p.check_media(name, png, self.policy)
        for path, data in [(name, png+b'!'), ('docs/media/other.png', png)]:
            with self.assertRaisesRegex(p.Blocked, 'image-needs-review'):
                p.check_media(path, data, self.policy)
        meta = png[:8] + bytes(4) + b'tEXt' + bytes(4) + png[8:]
        self.policy['media'][name].append(p.digest(meta))
        with self.assertRaisesRegex(p.Blocked, 'png-metadata'):
            p.check_media(name, meta, self.policy)

    def test_archives(self):
        with patch.object(p, 'documents', return_value={name:b'document' for name in p.DOCS}):
            p.check_zip(archive(), 'test', self.policy)
            for bad in [archive({'personal.txt': b''}), archive({'../hidden': b''}),
                        archive({'data.zip': b''}), archive(corrupt=True), archive(comment=b'!'),
                        archive({'LICENSE': b'changed'}), archive()+b'extra',
                        archive({p.PROGRAMS[0]: synthetic_pe()+self.key.encode()}),
                        archive({p.PROGRAMS[0]: synthetic_pe()+self.address.encode('utf-16le')})]:
                with self.assertRaises(p.Blocked):
                    p.check_zip(bad, 'test', self.policy)

    def test_bad_package_never_reaches_uploader(self):
        with patch.object(p, 'oid', return_value='tip'), patch.object(p, 'version', return_value='1.0.0'), \
             patch.object(p, 'audit'), patch.object(p, 'review_package', side_effect=p.Blocked('invalid')), \
             patch.object(p.sp, 'run') as upload:
            with self.assertRaises(p.Blocked):
                p.upload(None, self.policy)
            upload.assert_not_called()


if __name__ == '__main__':
    unittest.main()
