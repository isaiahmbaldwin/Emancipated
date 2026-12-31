"""Offline checks with synthetic bytes. Never load a real model or user reference."""
import hashlib
import importlib.util
import io
import json
from pathlib import Path
import tempfile
import threading
import unittest
from unittest.mock import patch, Mock, MagicMock

spec = importlib.util.spec_from_file_location('studio', Path(__file__).with_name('studio.py'))
studio = importlib.util.module_from_spec(spec)
spec.loader.exec_module(studio)


class StudioTest(unittest.TestCase):
    def test_manifest(self):
        for i in range(len(studio.CAT)):
            for path, url, size, sha in studio.files(i):
                self.assertTrue(path.is_relative_to(studio.ROOT))
                self.assertNotIn('..', path.parts)
                self.assertTrue(url.startswith('https://huggingface.co/'))
                self.assertGreater(size, 0)
                self.assertEqual(len(bytes.fromhex(sha)), 32)
            print(studio.CAT[i]['name'], sum(entry[2] for entry in studio.files(i)))

    def test_transfer(self):
        stop = threading.Event()
        data = b'synthetic'
        sha = hashlib.sha256(data).hexdigest()
        cat = [dict(repo='test', revision='fixture', files={'test.bin': (len(data), sha)})]
        with tempfile.TemporaryDirectory() as temp, patch.object(studio, 'ROOT', Path(temp)), \
                patch.object(studio, 'CAT', cat), patch.object(studio.urllib.request, 'build_opener') as opener:
            response = opener.return_value.open
            target = studio.folder(0) / 'test.bin'
            for payload in (b'wrongsize', b'', data + data):
                response.return_value = io.BytesIO(payload)
                with self.assertRaises(ValueError):
                    studio.prepare(0, True, stop, Mock())
                self.assertFalse(target.exists())
                self.assertFalse(target.with_suffix('.bin.part').exists())
            response.return_value = io.BytesIO(data)
            with self.assertRaises(InterruptedError):
                studio.prepare(0, True, stop, lambda _: stop.set())
            self.assertFalse(target.exists())
            self.assertFalse(target.with_suffix('.bin.part').exists())
            stop.clear()
            response.return_value = io.BytesIO(data)
            studio.prepare(0, True, stop, Mock())
            self.assertEqual(target.read_bytes(), data)
            response.reset_mock()
            studio.prepare(0, False, stop, Mock())
            response.assert_not_called()

    def test_pipeline_arguments(self):
        # Stop at the inference boundary. Never construct tensors or emit media.
        class Boundary(Exception):
            pass
        torch, diffusers = MagicMock(), MagicMock()
        torch.cuda.mem_get_info.return_value=(6000*1024**2,8192*1024**2)
        modules = {'torch': torch, 'diffusers': diffusers, 'safetensors.torch': MagicMock()}
        with patch.dict('sys.modules', modules), patch.object(studio, 'prepare'), \
                patch.object(studio, 'free_memory', return_value=7200):
            for i in range(studio.IMAGE):
                for ref in (None, object()):
                    with self.subTest(model=i, reference=bool(ref)):
                        if i in studio.MOTION:
                            cls = diffusers.AnimateDiffVideoToVideoPipeline if ref else diffusers.AnimateDiffPipeline
                            pipe = cls.return_value
                        elif ref:
                            pipe = diffusers.AutoPipelineForImage2Image.from_pipe.return_value
                        else:
                            pipe = diffusers.AutoPipelineForText2Image.from_pretrained.return_value
                        pipe.side_effect = Boundary
                        with self.assertRaises(Boundary):
                            studio.render(i, 'a tree', ref, threading.Event(), Mock())
                        args = pipe.call_args.kwargs
                        self.assertEqual(args['prompt'], 'a tree')
                        if i in studio.MOTION:
                            self.assertEqual(args['num_inference_steps'], studio.MOTION[i])
                            self.assertEqual(args['guidance_scale'], 3.)
                            if ref:
                                self.assertEqual(args['video'], [[ref] * 8])
                            else:
                                self.assertEqual(args['num_frames'], 8)
                        else:
                            self.assertIs(args.get('image'), ref)
                        pipe.maybe_free_model_hooks.assert_called()

    def test_remove_keeps_shared_files(self):
        cat = [dict(repo='a', revision='r0', files={'base': (1, ''), 'check': (1, '')}),
               dict(repo='b', revision='r1', files={'one': (1, ''), 'check': (1, '', 'a', 'r0')}),
               dict(repo='c', revision='r2', files={'two': (1, ''), 'check': (1, '', 'a', 'r0')})]
        with tempfile.TemporaryDirectory() as temp, patch.object(studio, 'ROOT', Path(temp)), \
                patch.object(studio, 'CAT', cat), patch.object(studio, 'MOTION', {}):
            for i in range(3):
                for path, *_ in studio.files(i):
                    path.parent.mkdir(exist_ok=True)
                    path.write_bytes(b'x')
            for i in (1, 0):
                studio.remove(i)
            self.assertFalse((Path(temp) / 'r1/one').exists())
            self.assertTrue(studio.installed(2))
            studio.remove(2)
            self.assertFalse((Path(temp) / 'r0/check').exists())

    def test_flagged_output_is_never_returned(self):
        for index in (studio.IMAGE, studio.VIDEO):
            for flagged in (True, False):
                with patch.object(studio, 'prepare'), patch.object(studio, 'free_memory', return_value=7200), \
                        patch.object(studio, 'compact_render', return_value=['frame']), \
                        patch.object(studio, 'withheld', return_value=flagged):
                    if flagged:
                        with self.assertRaisesRegex(ValueError, 'withheld'):
                            studio.render(index, 'a tree', None, threading.Event(), Mock())
                    else:
                        self.assertEqual(studio.render(index, 'a tree', None, threading.Event(), Mock()), ['frame'])

    def test_import(self):
        cat = json.loads(json.dumps(studio.CAT[:studio.BUILTIN]))
        with tempfile.TemporaryDirectory() as temp, patch.object(studio, 'ROOT', Path(temp) / 'media'), \
                patch.object(studio, 'CAT', cat), patch.object(studio, 'prepare') as prepare, \
                patch.object(studio, 'identify', return_value='Z-Image') as identify:
            def add(name, strict=True):
                path = Path(temp) / name
                path.write_bytes(b'weights')
                studio.import_model(path, strict, threading.Event(), Mock())
                return path
            for name in ('bad.ckpt', 'bad.pt'):
                with self.assertRaisesRegex(ValueError, 'gguf'):
                    add(name)
            identify.assert_not_called()
            identify.return_value = 'FLUX'
            with self.assertRaisesRegex(ValueError, 'not supported'):
                add('flux.gguf')
            identify.return_value = 'Z-Image'
            source = add('mine.gguf', False)
            index = studio.BUILTIN
            self.assertEqual((cat[index]['name'], studio.kind(index), cat[index]['strict']), ('mine', studio.IMAGE, False))
            # It uses the built-in encoder and decoder, in the order the engine is given them.
            self.assertEqual([f[0] for f in studio.files(index)][1:3], [f[0] for f in studio.files(studio.IMAGE)][1:3])
            self.assertEqual(prepare.call_args.args[0], index)
            for reference, strict in ((None, False), ('picture', True)):
                with patch.object(studio, 'free_memory', return_value=7200), \
                        patch.object(studio, 'compact_render', return_value=['frame']), \
                        patch.object(studio, 'withheld', return_value=False) as withheld:
                    studio.render(index, 'a tree', reference, threading.Event(), Mock())
                    self.assertEqual(withheld.call_args.args[2], strict)
            studio.remove(index)
            studio.load_imports()
            self.assertEqual(len(cat), studio.BUILTIN)
            self.assertTrue(source.exists())

    def test_busy_gpu(self):
        with patch.object(studio, 'free_memory', return_value=505), patch.object(studio, 'prepare') as load:
            for index in range(len(studio.CAT)):
                with self.assertRaisesRegex(ValueError, 'VRAM'):
                    studio.render(index, 'a tree', None, threading.Event(), Mock())
            load.assert_not_called()


if __name__ == '__main__':
    unittest.main()
