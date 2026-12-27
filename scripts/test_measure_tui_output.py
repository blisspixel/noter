"""Protect the independent row and cursor comparison for the PTY measurement."""

import unittest

from measure_tui_output import FRAME_END, HIDE, HOME, replay


class ReplayTests(unittest.TestCase):
    def test_whole_row_updates_keep_style_unicode_and_cursor(self):
        screen = [b"", b""]
        cursor = b"\x1b[2;5H"
        first = HIDE + HOME + b"title\r\noriginal" + cursor + FRAME_END
        before = replay(first, screen)
        styled = "\x1b[7m界e\u0301\x1b[0m".encode()
        patch = HIDE + b"\x1b[2;1H" + styled + cursor + FRAME_END
        self.assertEqual(replay(patch, screen), ((b"title", styled), cursor))
        self.assertEqual(before, ((b"title", b"original"), cursor))
        self.assertEqual(
            replay(HIDE + b"\x1b[1;1H" + FRAME_END, screen),
            ((b"title", styled), b"\x1b[1;1H"),
        )

    def test_incomplete_or_ambiguous_output_cannot_appear_equivalent(self):
        trailer = b"\x1b[1;1H" + FRAME_END
        for data in (
            HIDE + HOME + b"one row" + trailer,
            HIDE + b"\x1b[3;1Hbad" + trailer,
            HIDE + b"\x1b[1;2Hbad" + trailer,
            HIDE + b"unplaced" + trailer,
            HIDE + b"\x1b[0m" + FRAME_END,
            HIDE + trailer + HIDE + trailer,
            HIDE,
        ):
            with self.subTest(data=data), self.assertRaises(ValueError):
                replay(data, [b"", b""])
