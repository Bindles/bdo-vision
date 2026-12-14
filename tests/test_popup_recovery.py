import sys
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch
from PIL import Image
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'desktop'))
from loot_capture import recognize_feed


class PopupRecoveryTests(unittest.TestCase):
    def read(self, quantities):
        tsv = 'level\tblock_num\tpar_num\tline_num\tleft\ttop\twidth\theight\ttext\n5\t1\t1\t1\t20\t20\t200\t30\tMilk x4\n'
        outputs = ['Milk x4', '', '', tsv] + [f'Milk x{n}' for n in quantities]
        def run(*args, **kwargs):
            return SimpleNamespace(stdout=outputs.pop(0).encode(), stderr=b'', returncode=0)
        with patch('loot_capture.run_ocr', side_effect=run):
            return recognize_feed(Image.new('RGB', (350, 300), (190, 180, 170)),
                                  'tesseract', 'normal', False, '.', diagnostics=False)

    def test_two_narrow_passes_recover_exact_quantity(self):
        result = self.read([9, 4, 4])
        self.assertEqual([(e.item, e.quantity) for e in result['events']], [('Milk', 4)])

    def test_disagreement_cannot_invent_quantity(self):
        self.assertEqual(self.read([8, 9, 10])['events'], [])


if __name__ == '__main__': unittest.main()
