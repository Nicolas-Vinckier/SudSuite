import contextlib
import io
import unittest

from SudCore.console import run_cli


class RunCliTests(unittest.TestCase):
    def test_keyboard_interrupt_returns_130_without_traceback(self):
        def interrupted():
            raise KeyboardInterrupt

        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            code = run_cli(interrupted)

        self.assertEqual(code, 130)
        self.assertIn("Interrompu", output.getvalue())

    def test_end_of_input_is_handled_like_an_interrupt(self):
        def closed_input():
            raise EOFError

        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(run_cli(closed_input), 130)

    def test_exit_code_is_propagated(self):
        self.assertEqual(run_cli(lambda: 2), 2)
        self.assertEqual(run_cli(lambda: None), 0)


if __name__ == "__main__":
    unittest.main()
