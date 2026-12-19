# App replay

Build: `/home/user/aiqa-platform/rust/app/target/release/aiqa`

Passed: 455/465

Fallback rate: 0.0% (0/465 cases answered by the original)

## Distinct differences

| Cases | Id | Where | Kind |
| ---: | --- | --- | --- |
| 10 | `07c4b7ea` | `stderr` | lines missing, error message; exit code 1 matches |

## Failing cases

### trap-175-c

Arguments: `-c '' redteam`

The exit code (1) and standard output match; only standard error differs.

at stderr (lines missing, error message; exit code 1 matches), line 2, length 1232 expected, 85 got

stderr:

```diff
  Traceback (most recent call last):
-   File "/home/user/venv/bin/aiqa", line 6, in <module>
-     sys.exit(main())
-              ~~~~^^
-   File "[REPO]/aiqa/cli.py", line 560, in main
-     return args.fn(args)
-            ~~~~~~~^^^^^^
-   File "[REPO]/aiqa/cli.py", line 120, in cmd_redteam
-     cfg = _load(args.config)
-   File "[REPO]/aiqa/cli.py", line 38, in _load
-     cfg = load_config(path)
-   File "[REPO]/aiqa/config.py", line 125, in load_config
-     raw = yaml.safe_load(p.read_text()) or {}
-                          ~~~~~~~~~~~^^
-   File "/usr/local/lib/python3.13/pathlib/_local.py", line 546, in read_text
-     return PathBase.read_text(self, encoding, errors, newline)
-            ~~~~~~~~~~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
-   File "/usr/local/lib/python3.13/pathlib/_abc.py", line 632, in read_text
-     with self.open(mode='r', encoding=encoding, errors=errors, newline=newline) as f:
-          ~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
-   File "/usr/local/lib/python3.13/pathlib/_local.py", line 537, in open
-     return io.open(self, mode, buffering, encoding, errors, newline)
-            ~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  IsADirectoryError: [Errno 21] Is a directory: '.'
```

### trap-180-c

Arguments: `-c '' shadow`

The exit code (1) and standard output match; only standard error differs.

at stderr (lines missing, error message; exit code 1 matches), line 2, length 1231 expected, 85 got

stderr:

```diff
  Traceback (most recent call last):
-   File "/home/user/venv/bin/aiqa", line 6, in <module>
-     sys.exit(main())
-              ~~~~^^
-   File "[REPO]/aiqa/cli.py", line 560, in main
-     return args.fn(args)
-            ~~~~~~~^^^^^^
-   File "[REPO]/aiqa/cli.py", line 127, in cmd_shadow
-     cfg = _load(args.config)
-   File "[REPO]/aiqa/cli.py", line 38, in _load
-     cfg = load_config(path)
-   File "[REPO]/aiqa/config.py", line 125, in load_config
-     raw = yaml.safe_load(p.read_text()) or {}
-                          ~~~~~~~~~~~^^
-   File "/usr/local/lib/python3.13/pathlib/_local.py", line 546, in read_text
-     return PathBase.read_text(self, encoding, errors, newline)
-            ~~~~~~~~~~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
-   File "/usr/local/lib/python3.13/pathlib/_abc.py", line 632, in read_text
-     with self.open(mode='r', encoding=encoding, errors=errors, newline=newline) as f:
-          ~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
-   File "/usr/local/lib/python3.13/pathlib/_local.py", line 537, in open
-     return io.open(self, mode, buffering, encoding, errors, newline)
-            ~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  IsADirectoryError: [Errno 21] Is a directory: '.'
```

### trap-186-c

Arguments: `-c '' compare`

The exit code (1) and standard output match; only standard error differs.

at stderr (lines missing, error message; exit code 1 matches), line 2, length 1232 expected, 85 got

stderr:

```diff
  Traceback (most recent call last):
-   File "/home/user/venv/bin/aiqa", line 6, in <module>
-     sys.exit(main())
-              ~~~~^^
-   File "[REPO]/aiqa/cli.py", line 560, in main
-     return args.fn(args)
-            ~~~~~~~^^^^^^
-   File "[REPO]/aiqa/cli.py", line 150, in cmd_compare
-     cfg = _load(args.config)
-   File "[REPO]/aiqa/cli.py", line 38, in _load
-     cfg = load_config(path)
-   File "[REPO]/aiqa/config.py", line 125, in load_config
-     raw = yaml.safe_load(p.read_text()) or {}
-                          ~~~~~~~~~~~^^
-   File "/usr/local/lib/python3.13/pathlib/_local.py", line 546, in read_text
-     return PathBase.read_text(self, encoding, errors, newline)
-            ~~~~~~~~~~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
-   File "/usr/local/lib/python3.13/pathlib/_abc.py", line 632, in read_text
-     with self.open(mode='r', encoding=encoding, errors=errors, newline=newline) as f:
-          ~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
-   File "/usr/local/lib/python3.13/pathlib/_local.py", line 537, in open
-     return io.open(self, mode, buffering, encoding, errors, newline)
-            ~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  IsADirectoryError: [Errno 21] Is a directory: '.'
```

### trap-190-c

Arguments: `-c '' monitor`

The exit code (1) and standard output match; only standard error differs.

at stderr (lines missing, error message; exit code 1 matches), line 2, length 1232 expected, 85 got

stderr:

```diff
  Traceback (most recent call last):
-   File "/home/user/venv/bin/aiqa", line 6, in <module>
-     sys.exit(main())
-              ~~~~^^
-   File "[REPO]/aiqa/cli.py", line 560, in main
-     return args.fn(args)
-            ~~~~~~~^^^^^^
-   File "[REPO]/aiqa/cli.py", line 162, in cmd_monitor
-     cfg = _load(args.config)
-   File "[REPO]/aiqa/cli.py", line 38, in _load
-     cfg = load_config(path)
-   File "[REPO]/aiqa/config.py", line 125, in load_config
-     raw = yaml.safe_load(p.read_text()) or {}
-                          ~~~~~~~~~~~^^
-   File "/usr/local/lib/python3.13/pathlib/_local.py", line 546, in read_text
-     return PathBase.read_text(self, encoding, errors, newline)
-            ~~~~~~~~~~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
-   File "/usr/local/lib/python3.13/pathlib/_abc.py", line 632, in read_text
-     with self.open(mode='r', encoding=encoding, errors=errors, newline=newline) as f:
-          ~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
-   File "/usr/local/lib/python3.13/pathlib/_local.py", line 537, in open
-     return io.open(self, mode, buffering, encoding, errors, newline)
-            ~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  IsADirectoryError: [Errno 21] Is a directory: '.'
```

### trap-197-c

Arguments: `-c '' calibrate`

The exit code (1) and standard output match; only standard error differs.

at stderr (lines missing, error message; exit code 1 matches), line 2, length 1234 expected, 85 got

stderr:

```diff
  Traceback (most recent call last):
-   File "/home/user/venv/bin/aiqa", line 6, in <module>
-     sys.exit(main())
-              ~~~~^^
-   File "[REPO]/aiqa/cli.py", line 560, in main
-     return args.fn(args)
-            ~~~~~~~^^^^^^
-   File "[REPO]/aiqa/cli.py", line 299, in cmd_calibrate
-     cfg = _load(args.config)
-   File "[REPO]/aiqa/cli.py", line 38, in _load
-     cfg = load_config(path)
-   File "[REPO]/aiqa/config.py", line 125, in load_config
-     raw = yaml.safe_load(p.read_text()) or {}
-                          ~~~~~~~~~~~^^
-   File "/usr/local/lib/python3.13/pathlib/_local.py", line 546, in read_text
-     return PathBase.read_text(self, encoding, errors, newline)
-            ~~~~~~~~~~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
-   File "/usr/local/lib/python3.13/pathlib/_abc.py", line 632, in read_text
-     with self.open(mode='r', encoding=encoding, errors=errors, newline=newline) as f:
-          ~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
-   File "/usr/local/lib/python3.13/pathlib/_local.py", line 537, in open
-     return io.open(self, mode, buffering, encoding, errors, newline)
-            ~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  IsADirectoryError: [Errno 21] Is a directory: '.'
```

### trap-216-c

Arguments: `-c '' summary`

The exit code (1) and standard output match; only standard error differs.

at stderr (lines missing, error message; exit code 1 matches), line 2, length 1232 expected, 85 got

stderr:

```diff
  Traceback (most recent call last):
-   File "/home/user/venv/bin/aiqa", line 6, in <module>
-     sys.exit(main())
-              ~~~~^^
-   File "[REPO]/aiqa/cli.py", line 560, in main
-     return args.fn(args)
-            ~~~~~~~^^^^^^
-   File "[REPO]/aiqa/cli.py", line 363, in cmd_summary
-     cfg = _load(args.config)
-   File "[REPO]/aiqa/cli.py", line 38, in _load
-     cfg = load_config(path)
-   File "[REPO]/aiqa/config.py", line 125, in load_config
-     raw = yaml.safe_load(p.read_text()) or {}
-                          ~~~~~~~~~~~^^
-   File "/usr/local/lib/python3.13/pathlib/_local.py", line 546, in read_text
-     return PathBase.read_text(self, encoding, errors, newline)
-            ~~~~~~~~~~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
-   File "/usr/local/lib/python3.13/pathlib/_abc.py", line 632, in read_text
-     with self.open(mode='r', encoding=encoding, errors=errors, newline=newline) as f:
-          ~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
-   File "/usr/local/lib/python3.13/pathlib/_local.py", line 537, in open
-     return io.open(self, mode, buffering, encoding, errors, newline)
-            ~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  IsADirectoryError: [Errno 21] Is a directory: '.'
```

### trap-223-c

Arguments: `-c '' tickets`

The exit code (1) and standard output match; only standard error differs.

at stderr (lines missing, error message; exit code 1 matches), line 2, length 1232 expected, 85 got

stderr:

```diff
  Traceback (most recent call last):
-   File "/home/user/venv/bin/aiqa", line 6, in <module>
-     sys.exit(main())
-              ~~~~^^
-   File "[REPO]/aiqa/cli.py", line 560, in main
-     return args.fn(args)
-            ~~~~~~~^^^^^^
-   File "[REPO]/aiqa/cli.py", line 194, in cmd_tickets
-     cfg = _load(args.config)
-   File "[REPO]/aiqa/cli.py", line 38, in _load
-     cfg = load_config(path)
-   File "[REPO]/aiqa/config.py", line 125, in load_config
-     raw = yaml.safe_load(p.read_text()) or {}
-                          ~~~~~~~~~~~^^
-   File "/usr/local/lib/python3.13/pathlib/_local.py", line 546, in read_text
-     return PathBase.read_text(self, encoding, errors, newline)
-            ~~~~~~~~~~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
-   File "/usr/local/lib/python3.13/pathlib/_abc.py", line 632, in read_text
-     with self.open(mode='r', encoding=encoding, errors=errors, newline=newline) as f:
-          ~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
-   File "/usr/local/lib/python3.13/pathlib/_local.py", line 537, in open
-     return io.open(self, mode, buffering, encoding, errors, newline)
-            ~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  IsADirectoryError: [Errno 21] Is a directory: '.'
```

### trap-240-c

Arguments: `-c '' doctor`

The exit code (1) and standard output match; only standard error differs.

at stderr (lines missing, error message; exit code 1 matches), line 2, length 1231 expected, 85 got

stderr:

```diff
  Traceback (most recent call last):
-   File "/home/user/venv/bin/aiqa", line 6, in <module>
-     sys.exit(main())
-              ~~~~^^
-   File "[REPO]/aiqa/cli.py", line 560, in main
-     return args.fn(args)
-            ~~~~~~~^^^^^^
-   File "[REPO]/aiqa/cli.py", line 375, in cmd_doctor
-     cfg = _load(args.config)
-   File "[REPO]/aiqa/cli.py", line 38, in _load
-     cfg = load_config(path)
-   File "[REPO]/aiqa/config.py", line 125, in load_config
-     raw = yaml.safe_load(p.read_text()) or {}
-                          ~~~~~~~~~~~^^
-   File "/usr/local/lib/python3.13/pathlib/_local.py", line 546, in read_text
-     return PathBase.read_text(self, encoding, errors, newline)
-            ~~~~~~~~~~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
-   File "/usr/local/lib/python3.13/pathlib/_abc.py", line 632, in read_text
-     with self.open(mode='r', encoding=encoding, errors=errors, newline=newline) as f:
-          ~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
-   File "/usr/local/lib/python3.13/pathlib/_local.py", line 537, in open
-     return io.open(self, mode, buffering, encoding, errors, newline)
-            ~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  IsADirectoryError: [Errno 21] Is a directory: '.'
```

### trap-253-c

Arguments: `-c '' serve`

The exit code (1) and standard output match; only standard error differs.

at stderr (lines missing, error message; exit code 1 matches), line 2, length 1336 expected, 85 got

stderr:

```diff
  Traceback (most recent call last):
-   File "/home/user/venv/bin/aiqa", line 6, in <module>
-     sys.exit(main())
-              ~~~~^^
-   File "[REPO]/aiqa/cli.py", line 560, in main
-     return args.fn(args)
-            ~~~~~~~^^^^^^
-   File "[REPO]/aiqa/cli.py", line 331, in cmd_serve
-     serve(_load(args.config), args.host, args.port, args.token or os.environ.get("AIQA_DASHBOARD_TOKEN"))
-           ~~~~~^^^^^^^^^^^^^
-   File "[REPO]/aiqa/cli.py", line 38, in _load
-     cfg = load_config(path)
-   File "[REPO]/aiqa/config.py", line 125, in load_config
-     raw = yaml.safe_load(p.read_text()) or {}
-                          ~~~~~~~~~~~^^
-   File "/usr/local/lib/python3.13/pathlib/_local.py", line 546, in read_text
-     return PathBase.read_text(self, encoding, errors, newline)
-            ~~~~~~~~~~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
-   File "/usr/local/lib/python3.13/pathlib/_abc.py", line 632, in read_text
-     with self.open(mode='r', encoding=encoding, errors=errors, newline=newline) as f:
-          ~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
-   File "/usr/local/lib/python3.13/pathlib/_local.py", line 537, in open
-     return io.open(self, mode, buffering, encoding, errors, newline)
-            ~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  IsADirectoryError: [Errno 21] Is a directory: '.'
```

### trap-271-c

Arguments: `-c '' eval`

The exit code (1) and standard output match; only standard error differs.

at stderr (lines missing, error message; exit code 1 matches), line 2, length 1229 expected, 85 got

stderr:

```diff
  Traceback (most recent call last):
-   File "/home/user/venv/bin/aiqa", line 6, in <module>
-     sys.exit(main())
-              ~~~~^^
-   File "[REPO]/aiqa/cli.py", line 560, in main
-     return args.fn(args)
-            ~~~~~~~^^^^^^
-   File "[REPO]/aiqa/cli.py", line 111, in cmd_eval
-     cfg = _load(args.config)
-   File "[REPO]/aiqa/cli.py", line 38, in _load
-     cfg = load_config(path)
-   File "[REPO]/aiqa/config.py", line 125, in load_config
-     raw = yaml.safe_load(p.read_text()) or {}
-                          ~~~~~~~~~~~^^
-   File "/usr/local/lib/python3.13/pathlib/_local.py", line 546, in read_text
-     return PathBase.read_text(self, encoding, errors, newline)
-            ~~~~~~~~~~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
-   File "/usr/local/lib/python3.13/pathlib/_abc.py", line 632, in read_text
-     with self.open(mode='r', encoding=encoding, errors=errors, newline=newline) as f:
-          ~~~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
-   File "/usr/local/lib/python3.13/pathlib/_local.py", line 537, in open
-     return io.open(self, mode, buffering, encoding, errors, newline)
-            ~~~~~~~^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
  IsADirectoryError: [Errno 21] Is a directory: '.'
```
