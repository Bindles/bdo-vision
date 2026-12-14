import sys
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'desktop'))
from loot_capture import recognize_feed


class PopupRecoveryTests(unittest.TestCase):
    def read(self, *rows):
        tsv = 'level\tblock_num\tpar_num\tline_num\tleft\ttop\twidth\theight\ttext\n'
        for index, _ in enumerate(rows, start=1):
            tsv += f'5\t1\t1\t{index}\t20\t{index*40}\t200\t30\tMilk x4\n'
        outputs = iter(['Milk x4', '', '', tsv, *(f'Milk x{n}' for row in rows for n in row)])
        def run(*args, **kwargs):
            return SimpleNamespace(stdout=next(outputs).encode(), stderr=b'', returncode=0)
        with patch('loot_capture.run_ocr', side_effect=run):
            result = recognize_feed(Image.new('RGB', (350, 300), (190, 180, 170)),
                                    'tesseract', 'normal', False, '.', diagnostics=False)
        return [(event.item, event.quantity) for event in result['events']]

    def test_two_masks_recover_the_same_physical_row(self):
        self.assertEqual(self.read((9, 4, 4)), [('Milk', 4)])

    def test_other_rows_cannot_lend_a_vote(self):
        self.assertEqual(self.read((4, 8, 9), (7, 4, 10)), [])

    def test_two_identical_physical_rows_remain_two_drops(self):
        self.assertEqual(self.read((4, 4), (4, 4)), [('Milk', 4), ('Milk', 4)])
