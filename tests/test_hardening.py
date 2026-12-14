"""Release hardening: atomic state, verified backups and local instance identity."""
import json
import os
import sqlite3
import sys
import tempfile
import threading
import unittest
from contextlib import closing
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from unittest.mock import patch
from urllib.error import HTTPError
from urllib.request import Request, urlopen

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'desktop'))
import storage
from loot_tracker import LootLedger
from price_book import PriceBook
from planner_bridge import PlannerBridge
from loot_ui import LootTracker


ROOT = Path(__file__).resolve().parents[1]


class AtomicStateTests(unittest.TestCase):
    def test_atomic_write_replaces_without_leaving_a_temporary_file(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / 'settings.json'
            path.write_text('old', encoding='utf-8')
            storage.atomic_write_text(path, '{"new":true}')
            self.assertEqual(path.read_text(encoding='utf-8'), '{"new":true}')
            self.assertEqual(list(Path(folder).glob('.settings.json.*.tmp')), [])

    def test_failed_replace_preserves_the_previous_file(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / 'settings.json'
            path.write_text('old', encoding='utf-8')
            with patch.object(storage.os, 'replace', side_effect=OSError('disk full')):
                with self.assertRaises(OSError):
                    storage.atomic_write_text(path, 'new')
            self.assertEqual(path.read_text(encoding='utf-8'), 'old')
            self.assertEqual(list(Path(folder).glob('.settings.json.*.tmp')), [])

    def test_profile_identity_is_stable_and_does_not_contain_the_path(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder) / 'profile'
            first = storage.profile_id(root)
            self.assertEqual(first, storage.profile_id(root))
            self.assertEqual(len(first), 20)
            self.assertNotIn(str(root), first)
            self.assertNotEqual(first, storage.profile_id(Path(folder) / 'other'))


class BackupTests(unittest.TestCase):
    def test_backup_is_published_only_after_the_database_verifies(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder) / 'profile'
            root.mkdir()
            ledger = LootLedger(root / 'loot-history.sqlite3')
            ledger.add('Preserved', 4)
            ledger.close()
            saved = storage.backup_profile(root)
            self.assertTrue(saved.is_dir())
            self.assertFalse(any(path.name.endswith('.building') for path in saved.parent.iterdir()))
            with closing(sqlite3.connect(saved / 'loot-history.sqlite3')) as db:
                self.assertEqual(db.execute('PRAGMA integrity_check').fetchone()[0], 'ok')
                self.assertEqual(db.execute('SELECT SUM(quantity) FROM loot').fetchone()[0], 4)

    def test_corrupt_existing_target_is_preserved_then_replaced_by_legacy_migration(self):
        with tempfile.TemporaryDirectory() as folder:
            base = Path(folder)
            legacy = base / 'legacy'; root = base / 'profile'
            legacy.mkdir(); root.mkdir()
            ledger = LootLedger(legacy / 'loot-history.sqlite3')
            ledger.add('Preserved', 4)
            ledger.close()
            (root / 'loot-history.sqlite3').write_bytes(b'not a database')
            with patch.dict(os.environ, {'BDO_VISION_DATA_DIR': str(root)}):
                self.assertEqual(storage.prepare_storage(legacy), root.resolve())
            recovered = list(root.glob('loot-history.corrupt-*.sqlite3'))
            self.assertEqual(len(recovered), 1)
            self.assertEqual(recovered[0].read_bytes(), b'not a database')
            with closing(sqlite3.connect(root / 'loot-history.sqlite3')) as db:
                self.assertEqual(db.execute('SELECT SUM(quantity) FROM loot').fetchone()[0], 4)

    def test_failed_migration_never_publishes_a_partial_history_file(self):
        with tempfile.TemporaryDirectory() as folder:
            base = Path(folder)
            legacy = base / 'legacy'; root = base / 'profile'
            legacy.mkdir(); root.mkdir()
            ledger = LootLedger(legacy / 'loot-history.sqlite3')
            ledger.add('Preserved', 4)
            ledger.close()
            (legacy / 'settings.json').write_text('{"share_crafting_loot":true}', encoding='utf-8')
            with patch.dict(os.environ, {'BDO_VISION_DATA_DIR': str(root)}):
                with patch.object(storage, 'copy_database', side_effect=OSError('interrupted')):
                    with self.assertRaises(OSError):
                        storage.prepare_storage(legacy)
                self.assertFalse((root / 'loot-history.sqlite3').exists())
                self.assertFalse((root / 'settings.json').exists())
                self.assertEqual(storage.prepare_storage(legacy), root.resolve())
                with closing(sqlite3.connect(root / 'loot-history.sqlite3')) as db:
                    self.assertEqual(db.execute('SELECT SUM(quantity) FROM loot').fetchone()[0], 4)
                self.assertTrue(json.loads((root / 'settings.json').read_text(encoding='utf-8'))['share_crafting_loot'])

    def test_startup_backup_skips_an_unchanged_source_and_refreshes_after_a_change(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder) / 'profile'; root.mkdir()
            ledger = LootLedger(root / 'loot-history.sqlite3')
            ledger.add('First', 1)
            ledger.close()
            first = storage.backup_profile(root, 'startup', skip_if_unchanged=True)
            second = storage.backup_profile(root, 'startup', skip_if_unchanged=True)
            self.assertEqual(first, second)
            settings = root / 'settings.json'
            settings.write_text('{"same":true}', encoding='utf-8')
            third = storage.backup_profile(root, 'startup', skip_if_unchanged=True)
            self.assertNotEqual(first, third)
            settings.write_text('{"same":true}', encoding='utf-8')
            fourth = storage.backup_profile(root, 'startup', skip_if_unchanged=True)
            self.assertEqual(third, fourth)
            (third / 'settings.json').unlink()
            fifth = storage.backup_profile(root, 'startup', skip_if_unchanged=True)
            self.assertNotEqual(third, fifth)
            self.assertTrue((fifth / 'settings.json').exists())
            (fifth / 'loot-history.sqlite3').unlink()
            sixth = storage.backup_profile(root, 'startup', skip_if_unchanged=True)
            self.assertNotEqual(fifth, sixth)
            self.assertTrue((sixth / 'loot-history.sqlite3').exists())

    def test_startup_backup_refreshes_when_the_database_changes(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder) / 'profile'; root.mkdir()
            ledger = LootLedger(root / 'loot-history.sqlite3')
            ledger.add('First', 1)
            ledger.close()
            first = storage.backup_profile(root, 'startup', skip_if_unchanged=True)
            ledger = LootLedger(root / 'loot-history.sqlite3')
            ledger.add('Second', 2)
            ledger.close()
            third = storage.backup_profile(root, 'startup', skip_if_unchanged=True)
            self.assertNotEqual(first, third)
            self.assertTrue((first / 'loot-history.sqlite3').exists())
            self.assertTrue((third / 'loot-history.sqlite3').exists())

    def test_interrupted_backup_staging_is_cleaned_without_touching_final_copies(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder) / 'profile'; root.mkdir()
            backups = root / 'backups'; backups.mkdir()
            stale = backups / '.20261206-120000-000000-startup.building'
            stale.mkdir(); (stale / 'partial.sqlite3').write_bytes(b'partial')
            final = backups / '20261205-120000-000000-startup'
            final.mkdir(); (final / 'kept.txt').write_text('keep', encoding='utf-8')
            removed = storage.cleanup_stale_backups(root)
            self.assertEqual([path.name for path in removed], [stale.name])
            self.assertFalse(stale.exists())
            self.assertTrue((final / 'kept.txt').exists())

    def test_failed_backup_does_not_publish_a_partial_folder(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder) / 'profile'
            root.mkdir()
            ledger = LootLedger(root / 'loot-history.sqlite3')
            ledger.add('Preserved', 4)
            ledger.close()
            with patch.object(storage, 'copy_database', side_effect=OSError('disk full')):
                with self.assertRaises(OSError):
                    storage.backup_profile(root)
            backups = root / 'backups'
            if backups.exists():
                self.assertEqual(list(backups.iterdir()), [])
            with closing(sqlite3.connect(root / 'loot-history.sqlite3')) as db:
                self.assertEqual(db.execute('SELECT SUM(quantity) FROM loot').fetchone()[0], 4)

    def test_backup_root_link_cannot_escape_the_profile(self):
        with tempfile.TemporaryDirectory() as folder:
            profile = Path(folder) / 'profile'
            outside = Path(folder) / 'outside'
            profile.mkdir(); outside.mkdir()
            target = outside / '20260101-000000-000000-startup'
            target.mkdir()
            try:
                os.symlink(outside, profile / 'backups', target_is_directory=True)
            except (OSError, NotImplementedError):
                self.skipTest('Directory symlinks are unavailable on this host')
            self.assertEqual(storage.prune_backups(profile), [])
            self.assertTrue(target.is_dir())
            with self.assertRaises(OSError):
                storage.backup_profile(profile)

    def test_automatic_backup_retention_never_removes_manual_or_partial_folders(self):
        with tempfile.TemporaryDirectory() as folder:
            backups = Path(folder) / 'backups'
            backups.mkdir()
            for index in range(12):
                (backups / f'20260101-000000-{index:06d}-startup').mkdir()
            manual = backups / '20260101-000000-999999-manual'
            manual.mkdir()
            partial = backups / '.20260101-000000-999998-startup.building'
            partial.mkdir()
            removed = storage.prune_backups(folder, keep_auto=8)
            self.assertEqual(len(removed), 4)
            self.assertTrue(manual.is_dir())
            self.assertTrue(partial.is_dir())
            self.assertEqual(len([p for p in backups.iterdir() if p.name.endswith('-startup')]), 8)

    def test_ledger_waits_for_a_competing_sqlite_writer(self):
        with tempfile.TemporaryDirectory() as folder:
            ledger = LootLedger(Path(folder) / 'loot-history.sqlite3')
            self.assertGreaterEqual(ledger.db.execute('PRAGMA busy_timeout').fetchone()[0], 5000)
            ledger.close()


class LocalIdentityTests(unittest.TestCase):
    def test_health_uses_profile_identity_not_an_absolute_profile_path(self):
        bridge = PlannerBridge(ROOT / 'bdo-market-intelligence.html', ports=(0,), profile_id='profile-test')
        try:
            from urllib.request import urlopen
            with urlopen(bridge.base_url + '/health', timeout=3) as response:
                health = json.load(response)
            self.assertEqual(health['profile_id'], 'profile-test')
            self.assertNotIn('data_path', health)
        finally:
            bridge.close()

    def test_focus_existing_rejects_a_wrong_application_and_userinfo_url(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder) / 'profile'
            root.mkdir()
            seen = []

            class Handler(BaseHTTPRequestHandler):
                def do_GET(self):
                    body = json.dumps({'ok': True, 'app_id': 'not-bdo-vision', 'profile_id': storage.profile_id(root), 'instance_id': 'fake'}).encode()
                    self.send_response(200); self.send_header('Content-Type', 'application/json'); self.send_header('Content-Length', str(len(body))); self.end_headers(); self.wfile.write(body)

                def do_POST(self):
                    seen.append(self.path)
                    self.send_response(200); self.end_headers()

                def log_message(self, *args):
                    pass

            server = ThreadingHTTPServer(('127.0.0.1', 0), Handler)
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                port = server.server_address[1]
                (root / 'runtime-status.json').write_text(json.dumps({'base_url': f'http://127.0.0.1:{port}', 'profile_id': storage.profile_id(root)}), encoding='utf-8')
                self.assertFalse(storage.focus_existing(root))
                self.assertEqual(seen, [])
                self.assertFalse(storage.local_bridge_origin(f'http://127.0.0.1:{port}@evil.example'))
                self.assertFalse(storage.local_bridge_origin(f'http://127.0.0.1:{port}/hidden'))
            finally:
                server.shutdown(); server.server_close(); thread.join(3)

    def test_partial_close_still_marks_closed_and_closes_the_ledger(self):
        calls = []

        class Step:
            def __init__(self, name, fail=False):
                self.name = name; self.fail = fail
            def __call__(self, *args, **kwargs):
                calls.append(self.name)
                if self.fail: raise RuntimeError(self.name)
                return None

        class Inventory:
            def close(self): raise RuntimeError('inventory')

        tracker = object.__new__(LootTracker)
        tracker.closed = False; tracker.generation = 0
        tracker.app = type('App', (), {'inventory': Inventory()})()
        tracker.grind = type('Grind', (), {
            'live': type('Live', (), {
                'close_craft_metrics': Step('craft-metrics', True),
                'craft_panel': type('Panel', (), {'close': Step('craft-panel')})(),
            })(),
        })()
        tracker.auto_craft = type('Auto', (), {'save': Step('autosave')})()
        tracker.big_drops = type('Drops', (), {'close_toast': Step('toast')})()
        tracker.command_center = None
        tracker.guild = type('Guild', (), {'close': Step('guild')})()
        tracker.capture_clock = type('Clock', (), {'tick': Step('clock-tick'), 'save': Step('clock-save')})()
        tracker.silver = type('Silver', (), {'close': Step('silver')})()
        tracker.insights = type('Insights', (), {'close': Step('insights')})()
        tracker.ledger = type('Ledger', (), {'close': Step('ledger')})()
        tracker.close()
        self.assertTrue(tracker.closed)
        self.assertEqual(tracker.generation, 1)
        self.assertIn('ledger', calls)

    def test_database_failure_on_prices_is_a_json_503_not_a_dropped_connection(self):
        with tempfile.TemporaryDirectory() as folder:
            book = PriceBook(Path(folder) / 'loot-history.sqlite3')
            bridge = PlannerBridge(ROOT / 'bdo-market-intelligence.html', ports=(0,), price_book=book)
            try:
                with patch.object(book, 'all', side_effect=sqlite3.OperationalError('database is locked')):
                    with self.assertRaises(HTTPError) as error:
                        urlopen(bridge.base_url + '/prices', timeout=3)
                self.assertEqual(error.exception.code, 503)
                self.assertIn('busy', error.exception.read().decode('utf-8'))
                with urlopen(bridge.base_url + '/health', timeout=3) as reply:
                    self.assertEqual(reply.status, 200)
            finally:
                bridge.close()

    def test_focus_existing_requires_the_published_profile_identity(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder) / 'profile'
            root.mkdir()
            bridge = PlannerBridge(ROOT / 'bdo-market-intelligence.html', ports=(0,), profile_id=storage.profile_id(root))
            try:
                status = {'base_url': bridge.base_url, 'profile_id': storage.profile_id(root), 'pid': os.getpid()}
                (root / 'runtime-status.json').write_text(json.dumps(status), encoding='utf-8')
                self.assertTrue(storage.focus_existing(root))
                self.assertTrue(bridge.consume_show_request())
                status['profile_id'] = 'wrong-profile'
                (root / 'runtime-status.json').write_text(json.dumps(status), encoding='utf-8')
                self.assertFalse(storage.focus_existing(root))
            finally:
                bridge.close()

    def test_focus_existing_rejects_non_object_state_without_crashing(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder) / 'profile'
            root.mkdir()
            (root / 'runtime-status.json').write_text('[]', encoding='utf-8')
            self.assertFalse(storage.focus_existing(root))

            class Handler(BaseHTTPRequestHandler):
                def do_GET(self):
                    body = b'[]'
                    self.send_response(200); self.send_header('Content-Length', str(len(body))); self.end_headers(); self.wfile.write(body)

                def log_message(self, *args):
                    pass

            server = ThreadingHTTPServer(('127.0.0.1', 0), Handler)
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                port = server.server_address[1]
                (root / 'runtime-status.json').write_text(json.dumps({'base_url': f'http://127.0.0.1:{port}', 'profile_id': storage.profile_id(root)}), encoding='utf-8')
                self.assertFalse(storage.focus_existing(root))
            finally:
                server.shutdown(); server.server_close(); thread.join(3)

    def test_workerman_database_failure_is_a_json_503(self):
        with tempfile.TemporaryDirectory() as folder:
            class Book:
                path = str(Path(folder) / 'loot-history.sqlite3')
                def all(self, region):
                    raise sqlite3.OperationalError('database is locked')

            class Provider:
                def cached(self):
                    return {'jobs': [{'id': 'job'}]}

            bridge = PlannerBridge(ROOT / 'bdo-market-intelligence.html', ports=(0,), price_book=Book())
            try:
                with patch('workerman.reference_for', return_value=Provider()):
                    request = Request(bridge.base_url + '/workerman', json.dumps({'action': 'model', 'node': 'job', 'state': {}, 'assumptions': {}}).encode(), {'Content-Type': 'application/json'})
                    with self.assertRaises(HTTPError) as error:
                        urlopen(request, timeout=3)
                self.assertEqual(error.exception.code, 503)
                self.assertIn('busy', error.exception.read().decode('utf-8'))
            finally:
                bridge.close()

    def test_focus_existing_rejects_a_new_health_response_without_profile_identity(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder) / 'profile'
            root.mkdir()
            bridge = PlannerBridge(ROOT / 'bdo-market-intelligence.html', ports=(0,))
            try:
                status = {'base_url': bridge.base_url, 'pid': os.getpid()}
                (root / 'runtime-status.json').write_text(json.dumps(status), encoding='utf-8')
                self.assertFalse(storage.focus_existing(root))
            finally:
                bridge.close()


if __name__ == '__main__':
    unittest.main()
