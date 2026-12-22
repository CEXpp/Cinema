"""Release eligibility and integrity tests with a local simulated GitHub API."""
import hashlib
import io
import json
import runpy
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

updater = runpy.run_path(str(Path(__file__).resolve().parents[1]/'deploy'/'cinema-update.py'))
deploy = updater['deploy']
rev = 'a' * 40
repo = 'owner/cinema'
actor = {'login': 'owner'}
image = b'local test archive'
sha = hashlib.sha256(image).hexdigest()
run = dict(head_sha=rev, head_branch='main', head_repository={'full_name': repo},
           event='push', actor=actor, triggering_actor=actor, path='.github/workflows/cinema.yml',
           status='completed', conclusion='success')


class Releases(unittest.TestCase):
    def test_gate(self):
        validate = updater['validate']
        validate(run, repo, rev)
        for name, bad in [('event', 'pull_request'), ('actor', {'login': 'other'}),
                          ('head_branch', 'topic'), ('head_sha', '0'*40), ('conclusion', 'failure'),
                          ('triggering_actor', {'login': 'other'}), ('head_repository', {'full_name':'other/fork'})]:
            with self.subTest(name=name), self.assertRaises(RuntimeError):
                validate({**run, name: bad}, repo, rev)

    def test_activity(self):
        with tempfile.TemporaryDirectory() as folder, patch("subprocess.run") as run_check:
            root = Path(folder) / "cinema"
            vault = Path(folder) / "cinema-vault"
            root.mkdir()
            vault.mkdir()
            (vault / ".managed").touch()
            with patch.dict(deploy.__globals__, ROOT=root):
                busy = updater["busy"]
                self.assertFalse(busy())
                run_check.assert_not_called()
                (root / ".check-activity").touch()
                run_check.return_value.returncode = 0
                self.assertFalse(busy())
                self.assertEqual(run_check.call_count, 2)
                run_check.return_value.returncode = 75
                self.assertTrue(busy())
                run_check.return_value.returncode = 1
                with self.assertRaises(RuntimeError):
                    busy()

    def test_artifact(self):
        tag = 'build-' + rev
        asset = dict(name='cinema.tar.gz', size=len(image), digest='sha256:'+sha,
                     browser_download_url=f'https://github.com/{repo}/releases/download/{tag}/cinema.tar.gz')
        release = dict(draft=False, tag_name=tag, body=json.dumps(dict(sha=rev,run=1,sha256=sha)), assets=[asset])
        api = {'commits/main':{'sha':rev}, 'actions/runs/1':run, 'releases/tags/'+tag:release}
        with tempfile.TemporaryDirectory() as folder, patch('subprocess.run') as switch:
            fields = dict(ROOT=Path(folder),api=lambda _, path:api[path],fetch=lambda _:io.BytesIO(image))
            with patch.dict(deploy.__globals__, {**fields,'fetch':lambda _:io.BytesIO(b'x'*len(image))}):
                with self.assertRaises(RuntimeError):
                    deploy(repo)
            switch.assert_not_called()
            with patch.dict(deploy.__globals__, fields):
                deploy(repo)
                deploy(repo)
                self.assertEqual((Path(folder)/'.deployed').read_text().strip(),rev)
            switch.assert_called_once()


if __name__ == '__main__':
    unittest.main()
