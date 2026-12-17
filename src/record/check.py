def _magnesium_check(_payload):
    import ast, cmath, json, random, re, sys
    batch = json.loads(_payload)
    nonce = batch["nonce"]

    def say(index, result):
        sys.stdout.write("\n" + nonce + str(index) + ":" + json.dumps(result) + "\n")
        sys.stdout.flush()

    try:
        import sympy
        from sympy.parsing.sympy_parser import (
            auto_number,
            auto_symbol,
            convert_xor,
            eval_expr,
            factorial_notation,
            implicit_multiplication_application,
            parse_expr,
            repeated_decimals,
            stringify_expr,
        )
    except Exception:
        for index in range(len(batch["jobs"])):
            say(index, {"ok": False, "verdict": "error", "unavailable": True, "why": "sympy is not installed for compute"})
        return

    base = {}
    exec("from sympy import *", base)
    base.pop("__builtins__", None)
    for name in [name for name in base if len(name) == 1 and name not in ("E", "I")]:
        del base[name]
    base["sympy"] = sympy
    learner_steps = (
        auto_symbol,
        repeated_decimals,
        auto_number,
        factorial_notation,
        implicit_multiplication_application,
        convert_xor,
    )
    key_steps = (auto_symbol, auto_number, factorial_notation, convert_xor)
    calls = frozenset({
        "Integer", "Float", "Rational", "Symbol", "sqrt", "cbrt", "root", "exp", "log", "ln",
        "sin", "cos", "tan", "sec", "csc", "cot", "asin", "acos", "atan", "sinh", "cosh", "tanh",
        "Abs", "abs", "factorial", "binomial", "floor", "ceiling", "Max", "Min", "gamma", "erf",
    })
    constants = frozenset({"pi", "E", "I", "oo"})
    swaps = {
        "−": "-", "–": "-", "×": "*", "·": "*", "⋅": "*", "÷": "/",
        "π": "pi", "²": "**2", "³": "**3", "√": "sqrt ", "∞": "oo",
    }
    name_shape = re.compile(r"[A-Za-z][A-Za-z0-9_]{0,31}\Z")
    decimal_shape = re.compile(r"[+-]?\d*\.(\d+)\Z")
    positive_only = "the answer equals the key for positive values only, not where a variable is negative; it is right if the task keeps them positive (a key can say so with Symbol('x', positive=True))"
    named_equation = re.compile(r"Eq\(\s*[A-Za-z][A-Za-z0-9_]{0,31}\s*,(.+)\)\Z", re.S)

    class Unread(Exception):
        pass

    class Refused(Exception):
        pass

    class Unsure(Exception):
        pass

    def short(error):
        text = (type(error).__name__ + ": " + str(error)).replace("\n", " ")
        return text[:240]

    def tidy(text):
        if not isinstance(text, str):
            raise Unread("not text")
        text = text.strip().strip("$").strip().lstrip("\u2248~").strip()
        for old, new in swaps.items():
            text = text.replace(old, new)
        if text.count("=") == 1 and "==" not in text:
            left, right = text.split("=")
            if name_shape.match(left.strip()):
                text = right.strip()
        named = named_equation.match(text)
        if named:
            text = named.group(1).strip()
        if not text or len(text) > 400 or "__" in text or "\n" in text:
            raise Unread("not an expression")
        return text

    def vet(node, names):
        if isinstance(node, ast.Expression):
            return vet(node.body, names)
        if isinstance(node, ast.BinOp):
            if not isinstance(node.op, (ast.Add, ast.Sub, ast.Mult, ast.Div, ast.Pow)):
                raise Unread("operator")
            vet(node.left, names)
            return vet(node.right, names)
        if isinstance(node, ast.UnaryOp):
            if not isinstance(node.op, (ast.USub, ast.UAdd)):
                raise Unread("operator")
            return vet(node.operand, names)
        if isinstance(node, ast.Call):
            if not isinstance(node.func, ast.Name) or node.func.id not in calls or node.keywords:
                raise Unread("call")
            if node.func.id == "Symbol":
                if (
                    len(node.args) != 1
                    or not isinstance(node.args[0], ast.Constant)
                    or not isinstance(node.args[0].value, str)
                    or not name_shape.match(node.args[0].value)
                ):
                    raise Unread("name")
                return None
            for arg in node.args:
                if isinstance(arg, ast.Constant) and isinstance(arg.value, str):
                    if node.func.id not in ("Float", "Integer") or not re.match(r"[0-9.eE+-]{1,60}\Z", arg.value):
                        raise Unread("text")
                else:
                    vet(arg, names)
            return None
        if isinstance(node, ast.Name):
            if node.id not in names:
                raise Unread("name")
            return None
        if isinstance(node, ast.Constant):
            if type(node.value) not in (int, float):
                raise Unread("constant")
            return None
        if isinstance(node, ast.Tuple):
            for part in node.elts:
                vet(part, names)
            return None
        raise Unread("syntax")

    def parse(text, known=()):
        text = tidy(text)
        local = {str(symbol): symbol for symbol in known}
        if "e" not in local:
            local["e"] = sympy.E
        scope = {name: base[name] for name in calls | constants if name in base}
        scope["abs"] = sympy.Abs
        try:
            code = stringify_expr(text, local, scope, learner_steps)
            tree = ast.parse(code.strip(), mode="eval")
        except Unread:
            raise
        except Exception:
            raise Unread("not an expression")
        vet(tree, set(local) | constants | calls)
        try:
            value = eval_expr(code, local, scope)
        except Exception:
            raise Unread("not an expression")
        return shaped(value)

    def shaped(value):
        if isinstance(value, (tuple, list, sympy.Tuple)):
            parts = tuple(shaped(part) for part in value)
            if not parts or any(isinstance(part, tuple) for part in parts):
                raise Unread("shape")
            return parts
        if isinstance(value, bool):
            raise Unread("shape")
        if isinstance(value, (int, float)):
            value = sympy.sympify(value)
        elif hasattr(value, "dtype") and hasattr(value, "item") and getattr(value, "shape", None) == ():
            value = sympy.sympify(value.item())
        elif hasattr(value, "numerator") and hasattr(value, "denominator") and not isinstance(value, sympy.Basic):
            value = sympy.Rational(int(value.numerator), int(value.denominator))
        if not isinstance(value, sympy.Expr):
            raise Unread("shape")
        if value.has(sympy.nan, sympy.zoo) or value.atoms(sympy.core.function.AppliedUndef):
            raise Unread("shape")
        return value

    def shown(value):
        if isinstance(value, tuple):
            return "(" + ", ".join(shown(part) for part in value) + ")"
        if value.is_number and not value.is_Rational and not value.free_symbols and value.atoms(sympy.Float):
            return "{:.10g}".format(float(value))
        return str(value)[:300]

    def places(text):
        try:
            text = tidy(text)
        except Unread:
            return None
        if text.startswith("(") and text.endswith(")"):
            text = text[1:-1]
        return [rounded_to(part.strip()) for part in text.split(",")]

    def rounded_to(part):
        found = decimal_shape.match(part)
        if not found:
            return None
        figures = part.lstrip("+-").replace(".", "").lstrip("0")
        return len(found.group(1)) if len(figures) >= 2 else None

    def one(expected, given, digits):
        extra = given.free_symbols - expected.free_symbols
        if extra:
            return None
        if given == expected:
            return True
        gap = given - expected
        if gap == 0:
            return True
        symbols = sorted(expected.free_symbols | given.free_symbols, key=str)
        if not symbols:
            try:
                size = abs(complex(sympy.N(gap, 30)))
                scale = max(1.0, abs(complex(sympy.N(expected, 30))))
            except Exception:
                return None
            if size != size:
                return None
            allowed = 1e-9 * scale
            if digits is not None:
                allowed = max(allowed, 0.5 * 10.0 ** (-digits) * (1 + 1e-9))
            return size <= allowed
        try:
            if sympy.expand(gap) == 0:
                return True
        except Exception:
            pass
        seen = {True: 0, False: 0}
        for positive, point in sample_points(symbols):
            value = at(expected, point)
            other = at(given, point)
            if value is None or other is None:
                continue
            seen[positive] += 1
            if abs(other - value) > 1e-9 * max(1.0, abs(value)):
                if positive:
                    return False
                return positive_only if seen[True] >= 4 else None
        return True if seen[True] + seen[False] >= 4 else None

    def sample_points(symbols):
        dice = random.Random(20261207)
        points = []
        for turn in range(16):
            sizes = [sympy.Rational(dice.randint(31, 290), 97) for _ in symbols]
            if turn < 8:
                signs = [1] * len(symbols)
            elif turn == 8:
                signs = [-1] * len(symbols)
            else:
                signs = [dice.choice((1, -1)) for _ in symbols]
                if -1 not in signs:
                    signs[dice.randrange(len(signs))] = -1
            points.append((turn < 8, {symbol: sign * size for symbol, sign, size in zip(symbols, signs, sizes)}))
        return points

    def at(value, point):
        try:
            found = complex(sympy.N(value.subs(point), 25))
        except Exception:
            return None
        return found if cmath.isfinite(found) else None

    def same(expected, given, digits=None):
        if isinstance(expected, tuple) != isinstance(given, tuple):
            return None
        if isinstance(expected, tuple):
            if len(expected) != len(given):
                return None
            if not digits or len(digits) != len(given):
                digits = [None] * len(given)
            results = [one(a, b, d) for a, b, d in zip(expected, given, digits)]
            if any(result is None for result in results):
                return None
            if any(result is False for result in results):
                return False
            if positive_only in results:
                return positive_only
            return True
        return one(expected, given, digits[0] if digits and len(digits) == 1 else None)

    def key_of(source):
        source = source.strip()
        scope = dict(base)
        scope["e"] = sympy.E
        if re.search(r"\b(stats|scipy|np|numpy|math)\b", source):
            import math
            scope["math"] = math
            try:
                import numpy
                scope["np"] = scope["numpy"] = numpy
            except Exception:
                pass
            try:
                import scipy
                from scipy import stats
                scope["scipy"] = scipy
                scope["stats"] = stats
            except Exception:
                pass
            value = eval(as_python(source), scope)
        else:
            try:
                value = parse_expr(source, global_dict=scope, transformations=key_steps)
            except Exception:
                value = eval(as_python(source), dict(scope))
        return shaped(value)

    def as_python(source):
        code = compile(source, "<check_expr>", "eval", ast.PyCF_ONLY_AST)
        for node in ast.walk(code):
            if isinstance(node, ast.BinOp) and isinstance(node.op, ast.BitXor):
                raise Refused("check_expr is read as Python (it names math, np, scipy or stats, or sympy could not read it), where ^ is XOR, not a power; write ** for a power")
        return compile(code, "<check_expr>", "eval")

    def symbols_of(value):
        if isinstance(value, tuple):
            found = set()
            for part in value:
                found |= part.free_symbols
            return found
        return value.free_symbols

    def script_scope(source):
        def named(symbols):
            if isinstance(symbols, str):
                symbols = symbols.replace(",", " ").split()
            return {sympy.Symbol(str(symbol)) for symbol in symbols}

        def read(text, symbols=""):
            known = named(symbols)
            value = parse(text, known) if isinstance(text, str) else shaped(text)
            if symbols_of(value) - known:
                raise Unread("name")
            return value

        def equiv(answer, key, tol=None):
            right = parse(key) if isinstance(key, str) else shaped(key)
            left = parse(answer, symbols_of(right)) if isinstance(answer, str) else shaped(answer)
            if tol is not None and not isinstance(left, tuple) and not isinstance(right, tuple):
                gap = left - right
                if not gap.free_symbols:
                    return bool(abs(complex(sympy.N(gap, 30))) <= tol)
            held = same(right, left, places(answer) if isinstance(answer, str) else None)
            if held is None:
                raise Unread("compare")
            if held == positive_only:
                raise Unsure(positive_only)
            return held

        scope = dict(base)
        scope.update({"__name__": "__check__", "parse": read, "equiv": equiv, "re": re})
        if re.search(r"\b(stats|scipy|np|numpy|math)\b", source):
            import math
            scope["math"] = math
            try:
                import numpy
                from scipy import stats
                scope["np"] = numpy
                scope["stats"] = stats
            except Exception:
                pass
        exec(compile(source, "<check_script>", "exec"), scope)
        return scope

    def work(job):
        mode = job["mode"]
        if mode in ("pose_expr", "judge_expr"):
            try:
                expected = key_of(job["check"])
            except Unread:
                return {"ok": False, "verdict": "error", "why": "check_expr must evaluate to a number, an expression, or a tuple of them; use check_script for sets, intervals or several parts"}
            except Refused as error:
                return {"ok": False, "verdict": "error", "why": str(error)}
            except Exception as error:
                return {"ok": False, "verdict": "error", "why": "check_expr did not evaluate: " + short(error)}
            if mode == "pose_expr":
                return {"ok": True, "expected": shown(expected)}
            try:
                given = parse(job["answer"], symbols_of(expected))
            except Unread:
                return {"verdict": "error", "expected": shown(expected), "why": "the answer is not one expression"}
            verdict = same(expected, given, places(job["answer"]))
            if verdict is None:
                return {"verdict": "error", "expected": shown(expected), "why": "the answer could not be compared with the key"}
            if verdict == positive_only:
                return {"verdict": "error", "expected": shown(expected), "why": positive_only}
            return {"verdict": "pass" if verdict else "fail", "expected": shown(expected)}
        try:
            scope = script_scope(job["check"])
        except Exception as error:
            return {"ok": False, "verdict": "error", "why": "check_script did not run: " + short(error)}
        accept = scope.get("accept")
        expected = scope.get("expected")
        if not callable(accept) or not isinstance(expected, str) or not expected.strip() or len(expected) > 400:
            return {"ok": False, "verdict": "error", "why": "check_script must define expected, a correct answer as the learner would write it (text, at most 400 characters), and accept(answer), which returns True or False for an answer given as text"}
        expected = expected.strip()
        if mode == "pose_script":
            try:
                held = accept(expected)
            except Exception as error:
                return {"ok": False, "why": "check_script's accept(expected) raised " + short(error)}
            if held is not True:
                return {"ok": False, "why": "check_script's accept(expected) returned " + repr(held)[:60] + ": it must return True for its own expected answer"}
            return {"ok": True, "expected": expected}
        try:
            held = accept(job["answer"])
        except Unsure as error:
            return {"verdict": "error", "expected": expected, "why": str(error)}
        except Exception:
            return {"verdict": "error", "expected": expected, "why": "the check could not read the answer"}
        if held is True:
            return {"verdict": "pass", "expected": expected}
        if held is False:
            return {"verdict": "fail", "expected": expected}
        return {"verdict": "error", "expected": expected, "why": "the check could not read the answer"}

    for index, job in enumerate(batch["jobs"]):
        try:
            result = work(job)
        except (Exception, SystemExit):
            result = {"ok": False, "verdict": "error", "why": "the check stopped before it finished"}
        say(index, result)
