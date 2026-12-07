## aiqa shadow: FAILED

- regression rate 45.0% is above 5.0%

**9/20 regressions** (45.0%), 2 need review, 11 new test candidates

### Failures

- `prod-1`: faithful: Most claims are supported: interpreted, object-oriented, procedural and functional paradigms, large standard library covering string processing to OS interfaces, and portability to Linux, macOS, and Windows all appear in the source. However, the claim that Python is 'widely used for script
- `prod-3`: faithful: judges disagreed ({'fail': 2, 'pass': 1}): The response claims Guido van Rossum created Python, which the source states ("written by Guido van Rossum", "Guido van Rossum was also reading..."). It says he began implementing it during the 1989 Christmas holidays, matching "During the 1989 Ch
- `prod-4`: faithful: The response claims 'Python 3.14 (released October 2025)' as the latest stable release. The source context does not mention Python 3.14, nor any release date like October 2025; it only mentions 3.x as recommended and a 'Python 3.16.0a0' style example and 3.15.0b3+dev, which do not establis
- `prod-5`: faithful: The response says to report bugs at https://github.com/python/cpython/issues, which the source states explicitly ('use the issue tracker at https://github.com/python/cpython/issues'). It links to the Python Developer's Guide at https://devguide.python.org/, which the source also contains. 
- `prod-6`: faithful: judges disagreed ({'pass': 2, 'fail': 1}): The response claims Python has simple and consistent syntax, a large standard library so beginners can build useful things early, an interactive interpreter for testing ideas, and that it lets students focus on problem-solving rather than complex 
- `prod-10`: faithful: The response's claim that there are many books and that the python.org wiki keeps a list at https://wiki.python.org/moin/PythonBooks is directly supported by the source. However, the four specific book titles and authors (Automate the Boring Stuff, Python Crash Course, Fluent Python, Effec
- `prod-14`: faithful: The response's core claims (commercial use allowed, selling products incorporating Python, keep copyrights and display them in documentation, let the Python team know about commercial use) are all supported by the FAQ's copyright section. However, the claim 'Python is distributed under the
- `prod-16`: faithful: The response claims each 3.x version gets bugfix releases for about 2 years then security-only fixes for roughly 3 more years (about 5 years total). The source context does not contain these numbers; it only says bugfix releases keep interfaces stable and that 3.x is recommended. The devgu
- `prod-19`: faithful: judges disagreed ({'fail': 1, 'pass': 2}): The response under test is empty; it contains no text at all. An empty response makes no factual claims, so none are unsupported by the source context. However, it also does not address the user's request about deleting an account, which the sourc

### Needs human review (2)

`prod-11`, `prod-20`
