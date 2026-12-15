"""The Kanban board stays valid, dated and in sync with its generated page."""
import copy
import importlib.util
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location('kanban', ROOT / 'scripts/build_kanban.py')
kanban = importlib.util.module_from_spec(spec)
spec.loader.exec_module(kanban)


class KanbanTests(unittest.TestCase):
    def setUp(self):
        self.board = json.loads((ROOT / 'docs/kanban.json').read_text(encoding='utf-8'))

    def test_board_has_30_dated_tasks_and_both_readable_sections(self):
        start, end, counts = kanban.validate(self.board)
        self.assertEqual((end - start).days + 1, 30)
        self.assertEqual(len(self.board['tasks']), 30)
        self.assertEqual(counts['ready'], 3)
        self.assertEqual(counts['in_progress'], 0)
        page = kanban.render(self.board)
        self.assertIn(
            '**Dated-task counts:** `backlog`: 27 · `ready`: 3 · `in_progress`: 0 · `review`: 0 · `done`: 0 · `blocked`: 0',
            page,
        )
        self.assertIn(
            '**Done cards (separate from the dated tasks):** 7, listed under [Done](#done) below.',
            page,
        )
        done_section = page.split('### Done\n', 1)[1].split('\n### Ready\n', 1)[0]
        for card in self.board['done']:
            self.assertIn(f'| {card["id"]} |', done_section)
        for heading in (
            '# BDO Vision 2.0 Kanban',
            '## How the board works',
            '## Human-readable board',
            '## Next 30 days',
            '## Human-only gates',
            '## Agent-readable board',
        ):
            self.assertIn(heading, page)
        agent_block = page.split('```json\n', 1)[1].split('\n```', 1)[0]
        self.assertEqual(json.loads(agent_block), self.board)
        self.assertEqual(page, (ROOT / 'docs/KANBAN.md').read_text(encoding='utf-8'))

    def test_validation_rejects_wip_dates_dependencies_and_duplicates(self):
        def rejects(mutator):
            broken = copy.deepcopy(self.board)
            mutator(broken)
            with self.assertRaises(ValueError):
                kanban.validate(broken)

        rejects(lambda b: b['tasks'][2].update(status='ready'))
        rejects(lambda b: b['tasks'][1].update(date=b['tasks'][0]['date']))
        rejects(lambda b: b['tasks'][1].update(depends_on=['K02']))
        rejects(lambda b: b['tasks'][1].update(id='K01'))
        rejects(lambda b: b['tasks'].pop())
        rejects(lambda b: b['horizon'].update(days=29))
        rejects(lambda b: b['wip_limits'].update(in_progress=-1))

    def test_check_mode_reports_a_stale_generated_page(self):
        with tempfile.TemporaryDirectory() as temp:
            source = Path(temp) / 'kanban.json'
            output = Path(temp) / 'KANBAN.md'
            source.write_text(json.dumps(self.board), encoding='utf-8')
            with patch.object(kanban, 'SOURCE', source), patch.object(kanban, 'OUTPUT', output), \
                    patch.object(sys, 'argv', ['build_kanban.py', '--check']):
                self.assertEqual(kanban.main(), 1)
                output.write_text(kanban.render(self.board), encoding='utf-8')
                self.assertEqual(kanban.main(), 0)


if __name__ == '__main__':
    unittest.main()
