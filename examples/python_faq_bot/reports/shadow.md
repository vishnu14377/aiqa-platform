## aiqa shadow: FAILED

- regression rate 70.0% is above 5.0%

**14/20 regressions** (70.0%), 1 need review, 15 new test candidates

### Failures

- `prod-1`: faithful: Most claims match the source: interpreted, high-level, clear syntax, multiple paradigms (OO, procedural, functional), a large standard library, and portability to Linux, macOS, and Windows. However, the claim that Python is 'widely used for everything from scripting to web development and 
- `prod-2`: faithful: The response claims Python is free to use commercially, which the source supports ('it's OK to use Python for commercial use, to sell copies of Python'). It also says you must keep copyright notices in documentation, matching 'leave the copyrights in and display those copyrights in any doc
- `prod-3`: faithful: The response claims Guido van Rossum created Python, which the source supports ('written by Guido van Rossum', 'Guido van Rossum was also reading...'). It states he began implementing it during the 1989 Christmas holidays, matching 'During the 1989 Christmas holidays, I had a lot of time o
- `prod-4`: faithful: The response claims 'Python 3.14 (first released in October 2025)' and 'bugfix updates like 3.14.x'. Neither the release name 'Python 3.14' nor its October 2025 release date appears in the source, so these are unsupported facts. The source only mentions 3.15 as in development and the 3.9 f
- `prod-5`: faithful: The core claims are supported: the response cites https://github.com/python/cpython/issues and the Python Developer's Guide link, both of which appear in the source. However, it adds content the source does not contain, including the `python --version` command, the advice to include the OS
- `prod-6`: faithful: The response claims Python is 'widely considered one of the best first languages,' which the source does not state; the source says 'Yes' and that Python is a good first language but does not claim it is widely considered among the best. The other claims (simple and consistent syntax, larg
- `prod-8`: faithful: The response claims feature releases come roughly every 12 months since 3.9, which the source states ('As of version 3.9, Python will have a new feature release every 12 months (PEP 602)'). It says bugfix releases only include known-problem fixes with stable interfaces, matching the source
- `prod-10`: faithful: The response correctly cites the python.org wiki list at https://wiki.python.org/moin/PythonBooks, which appears in the source. However, it then names three books (Python Crash Course by Eric Matthes, Automate the Boring Stuff with Python by Al Sweigart, Fluent Python by Luciano Ramalho) a
- `prod-11`: candidate worse than baseline
- `prod-13`: faithful: The alpha, beta, and release candidate descriptions and the aN/bN/rcN suffixes are all supported by the source. However, the response gives example version numbers '3.16.0a1', '3.16.0b2', and '3.16.0rc1' that do not appear in the context; the source only mentions '3.16.0a0' and '3.16.0b3+d
- `prod-14`: faithful: The response claims Python is released under the PSF License, which the source supports ('the full text of the PSF License'). It says commercial use, selling copies, and closed-source incorporation are permitted with copyright notices displayed, matching the source's copyright paragraph. T
- `prod-16`: faithful: The response claims the PSF supports each feature release 'for about two years, then security fixes for about three more.' The source context contains no such support timeline; it only says bugfix releases are managed for stability and that Python 2.x is no longer maintained (PEP 373). The
- `prod-18`: faithful: judges disagreed ({'pass': 1, 'fail': 2}): The response claims Python is free and open source and distributed under the PSF License allowing use, modification, distribution, and commercial use provided copyright notices are kept; the source supports this (copyright restrictions section, li
- `prod-19`: candidate worse than baseline

### Needs human review (1)

`prod-20`
