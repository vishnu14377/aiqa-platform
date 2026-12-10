import json
import os
from manim import *

# Run from this folder (or set VIDEO_DIR): it holds narration.json, audio/ and marks.json.
BASE = os.environ.get("VIDEO_DIR", os.path.dirname(os.path.abspath(__file__)))

AUDIO = os.path.join(BASE, "audio")
DUR = json.load(open(f"{AUDIO}/durations.json"))
NARR = json.load(open(os.path.join(BASE, "narration.json")))
ORDER = list(NARR.keys())

BG = "#0C0E13"
FG = "#ECEFF4"
DIM = "#8A93A6"
FAINT = "#3A4050"
BLUE = "#58C4DD"
TEAL = "#5CD0B3"
GOLD = "#F0AC5F"
RED = "#FC6255"
GREEN = "#83C167"
PURPLE = "#A98BE0"
FONT = "Inter"
MONO = "DejaVu Sans Mono"
GATES = [("Generate", BLUE), ("Evaluate", TEAL), ("Red team", RED), ("Shadow", PURPLE)]


def T(s, size=28, color=FG, weight="NORMAL", font=FONT):
    return Text(s, font=font, font_size=size, color=color, weight=weight)


def pill(s, c, size=22):
    t = T(s, size, c, "MEDIUM")
    r = RoundedRectangle(corner_radius=0.2, width=t.width + 0.45, height=t.height + 0.3,
                         stroke_color=c, stroke_width=2, fill_color=c, fill_opacity=0.12)
    return VGroup(r, t.move_to(r))


def app_box(label="Your AI app", c=BLUE, w=2.6, h=1.6):
    box = RoundedRectangle(corner_radius=0.22, width=w, height=h, stroke_color=c, stroke_width=3,
                           fill_color=c, fill_opacity=0.07)
    b1 = RoundedRectangle(corner_radius=0.1, width=1.1, height=0.34, fill_color=c, fill_opacity=0.55,
                          stroke_width=0).move_to(box.get_center() + LEFT * 0.4 + UP * 0.28)
    b2 = RoundedRectangle(corner_radius=0.1, width=1.1, height=0.34, fill_color=DIM, fill_opacity=0.45,
                          stroke_width=0).move_to(box.get_center() + RIGHT * 0.4 + DOWN * 0.22)
    lab = T(label, 22, DIM).next_to(box, DOWN, 0.18)
    return VGroup(box, b1, b2, lab)


def doc_icon(c=DIM, s=1.0):
    w, h, f = 0.9, 1.15, 0.26
    page = Polygon([-w / 2, h / 2, 0], [w / 2 - f, h / 2, 0], [w / 2, h / 2 - f, 0], [w / 2, -h / 2, 0],
                   [-w / 2, -h / 2, 0], stroke_color=c, stroke_width=2.5, fill_color=c, fill_opacity=0.06)
    fold = VMobject(stroke_color=c, stroke_width=2.5).set_points_as_corners(
        [[w / 2 - f, h / 2, 0], [w / 2 - f, h / 2 - f, 0], [w / 2, h / 2 - f, 0]])
    lines = VGroup(*[Line([-w / 2 + 0.15, y, 0], [w / 2 - 0.15 - (0.22 if i == 3 else 0), y, 0],
                          stroke_width=2, stroke_color=c, stroke_opacity=0.6)
                     for i, y in enumerate([0.12, -0.08, -0.28, -0.48])])
    return VGroup(page, fold, lines).scale(s)


def person(c=GOLD, s=1.0):
    head = Circle(0.18, stroke_color=c, stroke_width=3, fill_color=c, fill_opacity=0.15).shift(UP * 0.3)
    body = Arc(radius=0.34, start_angle=0, angle=PI, stroke_color=c, stroke_width=3).shift(DOWN * 0.24)
    return VGroup(head, body).scale(s)


def model_icon(c=BLUE, s=1.0):
    hexa = RegularPolygon(6, stroke_color=c, stroke_width=3, fill_color=c, fill_opacity=0.1).scale(0.55)
    nodes = VGroup(*[Dot(hexa.get_center() + 0.25 * np.array([np.cos(a), np.sin(a), 0]), radius=0.05, color=c)
                     for a in np.linspace(0, TAU, 6, endpoint=False) + PI / 6])
    core = Dot(hexa.get_center(), radius=0.07, color=c)
    spokes = VGroup(*[Line(core.get_center(), n.get_center(), stroke_width=1.5, stroke_color=c,
                           stroke_opacity=0.6) for n in nodes])
    return VGroup(hexa, spokes, nodes, core).scale(s)


def card(c=BLUE, w=0.95, h=0.62):
    r = RoundedRectangle(corner_radius=0.08, width=w, height=h, stroke_color=c, stroke_width=2,
                         fill_color=c, fill_opacity=0.12)
    ls = VGroup(*[Line(ORIGIN, RIGHT * (w - 0.26 - k * 0.2), stroke_width=2, stroke_color=c, stroke_opacity=0.8)
                  for k in range(3)]).arrange(DOWN, buff=0.11, aligned_edge=LEFT)
    ls.move_to(r).align_to(r, LEFT).shift(RIGHT * 0.13)
    return VGroup(r, ls)


def stack(c=GOLD, n=4, label="golden test set"):
    discs = VGroup(*[RoundedRectangle(corner_radius=0.12, width=1.5, height=0.32, stroke_color=c, stroke_width=2.5,
                                      fill_color=c, fill_opacity=0.15) for _ in range(n)]).arrange(UP, buff=0.08)
    lab = T(label, 22, c).next_to(discs, DOWN, 0.2)
    return VGroup(discs, lab)


def tick(c=GREEN, s=0.28):
    return VMobject(stroke_color=c, stroke_width=6, joint_type=LineJointType.ROUND).set_points_as_corners(
        [[-0.5, 0, 0], [-0.15, -0.36, 0], [0.5, 0.4, 0]]).scale(s)


def xmark(c=RED, s=0.28):
    return VGroup(Line([-0.4, 0.4, 0], [0.4, -0.4, 0]), Line([0.4, 0.4, 0], [-0.4, -0.4, 0])).set_stroke(
        c, 6).scale(s / 0.7)


def lock(c=DIM, s=1.0):
    body = RoundedRectangle(corner_radius=0.06, width=0.5, height=0.4, stroke_color=c, stroke_width=2.5,
                            fill_color=c, fill_opacity=0.2)
    shackle = Arc(radius=0.16, start_angle=0, angle=PI, stroke_color=c, stroke_width=2.5).next_to(body, UP, 0)
    return VGroup(body, shackle).scale(s)


def header(n, name, c):
    circ = Circle(0.3, stroke_color=c, stroke_width=3, fill_color=c, fill_opacity=0.12)
    num = T(str(n), 28, c, "SEMIBOLD").move_to(circ)
    lab = T(name, 30, FG, "MEDIUM").next_to(circ, RIGHT, 0.25)
    return VGroup(circ, num, lab).to_corner(UL, buff=0.6)


def gate_row(size=2.0, buff=0.5):
    gates = VGroup()
    for i, (name, c) in enumerate(GATES):
        sq = RoundedRectangle(corner_radius=0.2, width=size, height=size, stroke_color=c, stroke_width=3,
                              fill_color=c, fill_opacity=0.08)
        num = T(str(i + 1), 54, c, "SEMIBOLD").move_to(sq).shift(UP * 0.22)
        lab = T(name, 22, FG).next_to(num, DOWN, 0.22)
        gates.add(VGroup(sq, num, lab))
    return gates.arrange(RIGHT, buff=buff)


def trip(points, color=BLUE, shapes=None, rt=2.0, r=0.09, keep=False):
    """A dot that travels through waypoints; shapes[i] (optional) is morphed into at waypoint i."""
    q = Dot(points[0], radius=r, color=color)
    anims = [FadeIn(q, run_time=0.15)]
    seg = (rt - 0.3) / (len(points) - 1)
    for i in range(1, len(points)):
        anims.append(MoveAlongPath(q, Line(points[i - 1], points[i]), run_time=seg, rate_func=smooth))
        if shapes and i < len(shapes) and shapes[i] is not None:
            anims.append(Transform(q, shapes[i].copy().move_to(points[i]), run_time=0.15))
    if not keep:
        anims.append(FadeOut(q, run_time=0.15))
    return Succession(*anims), q


class Explainer(Scene):
    def construct(self):
        self.camera.background_color = BG
        self.marks = {}
        self.wait(0.4)
        for key in ORDER:
            getattr(self, key)()
        self.wait(0.6)
        json.dump(self.marks, open(os.path.join(BASE, "marks.json"), "w"), indent=1)

    # ---- timing helpers -------------------------------------------------
    def start(self, key):
        self.add_sound(f"{AUDIO}/{key}.wav")
        self.t0 = self.renderer.time
        self.dur = DUR[key]
        self.text = NARR[key]
        self.marks[key] = self.t0

    def until(self, phrase, lead=0.15):
        i = self.text.index(phrase)
        t = self.t0 + 0.15 + (i / len(self.text)) * (self.dur - 0.55) - lead
        dt = t - self.renderer.time
        if dt > 1 / 30:
            self.wait(dt)

    def finish(self, extra=0.0):
        dt = self.t0 + self.dur + extra - self.renderer.time
        if dt > 1 / 30:
            self.wait(dt)

    def clear_all(self, rt=0.6, keep=()):
        mobs = [m for m in self.mobjects if m not in keep]
        if mobs:
            self.play(*[FadeOut(m) for m in mobs], run_time=rt)

    # ---- 0. hook --------------------------------------------------------
    def s00_hook(self):
        self.start("s00_hook")
        app = app_box("AI application").move_to(ORIGIN)
        self.play(FadeIn(app, scale=0.92), run_time=1.0)
        a1, q = trip([LEFT * 6.2, app[0].get_left(), RIGHT * 4.6], BLUE,
                     shapes=[None, Dot(radius=0.11, color=GREEN), None], rt=2.0, r=0.11, keep=True)
        self.play(a1)
        ans = q
        tags = VGroup(pill("prompt", GOLD), pill("model", GOLD), pill("tool", GOLD))
        tags[0].move_to(app[0].get_top() + UP * 0.75 + LEFT * 2.0)
        tags[1].move_to(app[0].get_top() + UP * 1.05)
        tags[2].move_to(app[0].get_top() + UP * 0.75 + RIGHT * 2.0)
        for phrase, tg in zip(["a prompt", "a model", "a tool"], tags):
            self.until(phrase)
            self.play(FadeIn(tg, shift=DOWN * 0.25), app[0].animate.set_stroke(GOLD), run_time=0.45)
        self.until("something can quietly break")
        self.play(app[0].animate.set_stroke(RED), ans.animate.set_color(RED).scale(1.3),
                  Wiggle(app, scale_value=1.04, rotation_angle=0.015 * TAU), run_time=1.2)
        self.until("And unlike")
        self.play(FadeOut(tags), FadeOut(ans), app[0].animate.set_stroke(BLUE), run_time=0.6)
        self.until("the same question")
        outs = [Dot(radius=0.12, color=GREEN), Square(0.24, color=GOLD, fill_opacity=1),
                Triangle(color=RED, fill_opacity=1).scale(0.16)]
        ends = [RIGHT * 4.8 + UP * 1.4, RIGHT * 4.8, RIGHT * 4.8 + DOWN * 1.4]
        trips, keeps = [], []
        for o, e in zip(outs, ends):
            a, m = trip([LEFT * 6.2, app[0].get_left(), e], BLUE, shapes=[None, o, None], rt=2.2, r=0.11, keep=True)
            trips.append(a)
            keeps.append(m)
        self.play(LaggedStart(*trips, lag_ratio=0.35))
        self.until("So how do you test")
        qm = T("?", 110, FG, "LIGHT").next_to(VGroup(*keeps), RIGHT, 0.5)
        self.play(Write(qm), run_time=1.0)
        self.finish()
        self.clear_all()

    # ---- 1. overview ----------------------------------------------------
    def s01_overview(self):
        self.start("s01_overview")
        title = T("aiqa", 110, FG, "SEMIBOLD").shift(UP * 0.9)
        self.play(Write(title), run_time=1.2)
        term = VGroup(RoundedRectangle(corner_radius=0.15, width=3.0, height=0.8, stroke_color=DIM, stroke_width=2,
                                       fill_color=FAINT, fill_opacity=0.35))
        term.add(T("$ aiqa ci", 28, FG, font=MONO).move_to(term[0]))
        yaml = VGroup(doc_icon(DIM, 0.6))
        yaml.add(T("qa.yaml", 26, FG, font=MONO).next_to(yaml[0], RIGHT, 0.25))
        VGroup(term, yaml).arrange(RIGHT, buff=1.2).next_to(title, DOWN, 0.8)
        self.until("one command")
        self.play(FadeIn(term, shift=UP * 0.2), run_time=0.6)
        self.until("one config file")
        self.play(FadeIn(yaml, shift=UP * 0.2), run_time=0.6)
        self.until("Inside are four gates")
        top = VGroup(title, term, yaml)
        gates = gate_row().shift(DOWN * 0.6 + LEFT * 0.7)
        self.play(top.animate.scale(0.5).to_edge(UP, buff=0.5), run_time=0.8)
        self.play(LaggedStart(*[FadeIn(g, shift=UP * 0.3) for g in gates], lag_ratio=0.25), run_time=1.4)
        users = VGroup(person(DIM, 0.7), person(DIM, 0.7), person(DIM, 0.7)).arrange(RIGHT, buff=0.08)
        users.next_to(gates, RIGHT, 0.5)
        ulab = T("users", 22, DIM).next_to(users, DOWN, 0.25)
        self.until("every change")
        token = VGroup(Circle(0.2, stroke_color=GOLD, stroke_width=4), Dot(radius=0.08, color=GOLD))
        token.move_to(gates[0].get_left() + LEFT * 0.9)
        self.play(FadeIn(token), FadeIn(users), FadeIn(ulab), run_time=0.5)
        for g in gates:
            self.play(token.animate.move_to(g[0].get_bottom() + UP * 0.35), g[0].animate.set_fill(opacity=0.3),
                      run_time=0.45)
        self.play(token.animate.move_to(users.get_bottom() + DOWN * 0.0 + LEFT * 0.0).scale(0.01),
                  users.animate.set_color(GOLD), run_time=0.6)
        self.finish()
        self.clear_all()

    # ---- 2. gate 1 ------------------------------------------------------
    def s02_gate1(self):
        self.start("s02_gate1")
        hdr = header(1, "Generate", BLUE)
        doc = doc_icon(DIM, 1.1).move_to(LEFT * 5.4 + DOWN * 0.2)
        dlab = T("product docs", 20, DIM).next_to(doc, DOWN, 0.25)
        self.play(FadeIn(hdr, shift=RIGHT * 0.2), FadeIn(doc), FadeIn(dlab), run_time=0.8)
        model = model_icon(BLUE).move_to(LEFT * 3.0 + DOWN * 0.2)
        mlab = T("model", 20, BLUE).next_to(model, DOWN, 0.25)
        self.until("A model reads")
        arr = Arrow(doc.get_right(), model.get_left(), buff=0.2, stroke_width=3, color=DIM,
                    max_tip_length_to_length_ratio=0.15)
        self.play(GrowArrow(arr), FadeIn(model, scale=0.8), FadeIn(mlab), run_time=0.8)
        self.until("writes candidate")
        cards = VGroup(*[card(BLUE) for _ in range(6)]).arrange_in_grid(3, 2, buff=(0.3, 0.25))
        cards.move_to(LEFT * 0.4 + DOWN * 0.2)
        self.play(LaggedStart(*[GrowFromPoint(c, model.get_center()) for c in cards], lag_ratio=0.15),
                  Rotate(model[0], PI / 3), run_time=1.4)
        # detail of one card
        self.until("a question")
        dbox = RoundedRectangle(corner_radius=0.15, width=6.3, height=2.3, stroke_color=BLUE, stroke_width=2,
                                fill_color=BG, fill_opacity=0.95).move_to(RIGHT * 3.75 + DOWN * 0.2)
        link = DashedLine(cards[1].get_right(), dbox.get_left(), stroke_width=2, color=BLUE, dash_length=0.08)
        rows = VGroup(
            VGroup(T("question", 18, DIM), T("How long is the return window?", 22, FG)),
            VGroup(T("expected", 18, DIM), T("30 days from delivery", 22, FG)),
            VGroup(T("checks", 18, DIM), T("contains “30”  ·  faithful", 22, FG)),
        )
        for r in rows:
            r.arrange(RIGHT, buff=0.3, aligned_edge=DOWN)
        rows.arrange(DOWN, buff=0.35, aligned_edge=LEFT)
        for r in rows:  # align values in a column
            r[1].align_to(rows[0][0].get_right() + RIGHT * 0.3, LEFT)
        rows.move_to(dbox).align_to(dbox, LEFT).shift(RIGHT * 0.35)
        self.play(Create(link), FadeIn(dbox), cards[1][0].animate.set_fill(opacity=0.4), run_time=0.6)
        self.play(FadeIn(rows[0], shift=RIGHT * 0.15), run_time=0.5)
        self.until("the expected answer")
        self.play(FadeIn(rows[1], shift=RIGHT * 0.15), run_time=0.5)
        self.until("the checks to run")
        self.play(FadeIn(rows[2], shift=RIGHT * 0.15), run_time=0.5)
        self.until("But a model")
        self.play(FadeOut(VGroup(dbox, rows, link)), cards[1][0].animate.set_fill(opacity=0.12), run_time=0.6)
        self.play(model.animate.set_opacity(0.25), mlab.animate.set_opacity(0.3), run_time=0.8)
        self.until("A person reviews")
        who = person(GOLD, 1.1).move_to(RIGHT * 2.3 + UP * 1.6)
        wlab = T("person", 20, GOLD).next_to(who, RIGHT, 0.2)
        gold = stack(GOLD).move_to(RIGHT * 5.3 + DOWN * 0.4)
        self.play(FadeIn(who, shift=DOWN * 0.2), FadeIn(wlab), run_time=0.6)
        col = VGroup(*[c.copy() for c in cards]).arrange(DOWN, buff=0.12).scale(0.8).move_to(RIGHT * 1.6 + DOWN * 0.7)
        self.play(*[c.animate.move_to(t.get_center()).scale(0.8) for c, t in zip(cards, col)], run_time=0.9)
        verdict = [True, True, False, True, False, True]
        marks = VGroup(*[(tick() if ok else xmark()).next_to(c, RIGHT, 0.3) for c, ok in zip(cards, verdict)])
        self.play(LaggedStart(*[Create(m) for m in marks], lag_ratio=0.2), run_time=1.4)
        rej = VGroup(*[VGroup(c, m) for c, m, ok in zip(cards, marks, verdict) if not ok])
        acc = [c for c, ok in zip(cards, verdict) if ok]
        acc_marks = VGroup(*[m for m, ok in zip(marks, verdict) if ok])
        self.play(rej.animate.shift(DOWN * 0.4).set_opacity(0), run_time=0.6)
        self.remove(rej)
        self.until("golden test set", lead=0.6)
        self.play(FadeIn(gold[1]), FadeOut(acc_marks),
                  *[Transform(c, d) for c, d in zip(acc, gold[0])], run_time=1.0)
        self.play(Indicate(gold[0], color=GOLD, scale_factor=1.06), run_time=0.7)
        self.finish()
        keep = VGroup(*acc, gold[1])
        self.play(*[FadeOut(m) for m in self.mobjects if m not in acc and m is not gold[1]],
                  keep.animate.move_to(LEFT * 4.6 + DOWN * 0.3), run_time=0.7)
        self.golden = keep

    # ---- 3. gate 2 ------------------------------------------------------
    def s03_gate2(self):
        self.start("s03_gate2")
        hdr = header(2, "Evaluate", TEAL)
        app = app_box().move_to(RIGHT * 3.4 + UP * 0.4)
        self.play(FadeIn(hdr, shift=RIGHT * 0.2), FadeIn(app, scale=0.92), run_time=0.8)
        tray = Line(LEFT * 1.6, RIGHT * 2.2, stroke_color=FAINT, stroke_width=3).move_to(DOWN * 1.9 + RIGHT * 0.3)
        tlab = T("to grading", 20, DIM).next_to(tray, DOWN, 0.2)
        g = self.golden[0]
        src = VGroup(*self.golden[:-1]).get_right() + RIGHT * 0.15
        self.play(Create(tray), FadeIn(tlab), run_time=0.5)
        trips = []
        n = 9
        for i in range(n):
            dst = tray.get_left() + RIGHT * (0.2 + i * (tray.get_length() - 0.4) / (n - 1)) + UP * 0.2
            a, _ = trip([src, app[0].get_left(), app[0].get_bottom(), dst], TEAL,
                        shapes=[None, Dot(radius=0.09, color=FG), None, None], rt=2.4, keep=True)
            trips.append(a)
        self.play(LaggedStart(*trips, lag_ratio=0.22))
        self.finish()
        self.play(*[FadeOut(m) for m in self.mobjects if m is not app], run_time=0.6)
        self.app = app

    # ---- 4. gate 3 ------------------------------------------------------
    def s04_gate3(self):
        self.start("s04_gate3")
        app = self.app
        hdr = header(3, "Red team", RED)
        lib = RoundedRectangle(corner_radius=0.2, width=4.1, height=3.2, stroke_color=RED, stroke_width=2.5,
                               fill_color=RED, fill_opacity=0.05).move_to(LEFT * 4.3 + DOWN * 0.1)
        llab = T("attack library", 20, RED).next_to(lib, DOWN, 0.2)
        self.play(FadeIn(hdr, shift=RIGHT * 0.2), Create(lib), FadeIn(llab), run_time=0.9)
        names = ["prompt injection", "leak hidden instructions", "leak personal data", "call forbidden tools"]
        phrases = ["prompt injections", "attempts to leak", "personal data", "tricks to call tools"]
        rows = VGroup()
        for nm in names:
            tri = Triangle(color=RED, fill_opacity=0.9, stroke_width=0).scale(0.11)
            rows.add(VGroup(tri, T(nm, 21, FG).next_to(tri, RIGHT, 0.2)))
        rows.arrange(DOWN, buff=0.38, aligned_edge=LEFT).move_to(lib).align_to(lib, LEFT).shift(RIGHT * 0.35)
        for ph, r in zip(phrases, rows):
            self.until(ph)
            self.play(FadeIn(r, shift=RIGHT * 0.15), run_time=0.45)
        shield = Arc(radius=1.35, start_angle=PI - 0.75, angle=1.5, stroke_color=TEAL, stroke_width=5)
        shield.move_to(app[0].get_left() + LEFT * 0.35)
        self.until("Each attack is mutated")
        base = rows[0][0]
        seed = base.copy()
        self.add(seed)
        self.play(seed.animate.move_to(LEFT * 0.6 + DOWN * 0.1).scale(1.6), run_time=0.7)
        variants = VGroup(*[seed.copy().set_fill(c) for c in [RED, "#FF8A65", "#E57373", GOLD]])
        offs = [UP * 1.2, UP * 0.4, DOWN * 0.4, DOWN * 1.2]
        self.play(*[v.animate.move_to(LEFT * 0.2 + o).rotate(i * PI / 7) for i, (v, o) in enumerate(zip(variants, offs))],
                  FadeOut(seed), run_time=0.8)
        self.until("one idea becomes many")
        self.play(Create(shield), run_time=0.5)
        trips = []
        rng = np.random.default_rng(3)
        for i in range(12):
            y0 = rng.uniform(-1.3, 1.1)
            y1 = rng.uniform(-0.8, 0.8)
            tri = Triangle(color=RED, fill_opacity=0.9, stroke_width=0).scale(0.1)
            hit = shield.point_from_proportion(0.5 + y1 / 2.2)
            a, _ = trip([lib.get_right() + UP * y0 * 0.6, hit], RED, rt=1.2, r=0.08)
            trips.append(a)
        self.play(FadeOut(variants, run_time=0.4), LaggedStart(*trips, lag_ratio=0.1),
                  Succession(Wait(1.0), Indicate(shield, color=TEAL, scale_factor=1.05, run_time=1.2)))
        self.finish()
        self.play(*[FadeOut(m) for m in self.mobjects if m is not app], run_time=0.6)

    # ---- 5. gate 4 ------------------------------------------------------
    def s05_gate4(self):
        self.start("s05_gate4")
        cur = self.app
        hdr = header(4, "Shadow", PURPLE)
        users = VGroup(*[person(DIM, 0.6) for _ in range(3)]).arrange(DOWN, buff=0.15).move_to(LEFT * 5.4 + UP * 0.1)
        ulab = T("real users", 20, DIM).next_to(users, DOWN, 0.2)
        cur_t = app_box("current version", BLUE, 2.3, 1.3).move_to(LEFT * 0.4 + UP * 1.45)
        new = app_box("new version", PURPLE, 2.3, 1.3).move_to(LEFT * 0.4 + DOWN * 1.55)
        self.play(FadeIn(hdr, shift=RIGHT * 0.2), Transform(cur, cur_t), FadeIn(users), FadeIn(ulab), run_time=1.0)
        self.until("Real user traffic")
        trips = []
        for i in range(4):
            a, _ = trip([users.get_right() + UP * (0.4 - i * 0.25), cur[0].get_left(), users.get_right()], BLUE,
                        shapes=[None, Dot(radius=0.09, color=GREEN), None], rt=2.0)
            trips.append(a)
        self.play(LaggedStart(*trips, lag_ratio=0.3))
        self.until("a copy is replayed")
        self.play(FadeIn(new, scale=0.92), run_time=0.6)
        cmp_box = RoundedRectangle(corner_radius=0.2, width=2.6, height=3.4, stroke_color=DIM, stroke_width=2,
                                   fill_color=FAINT, fill_opacity=0.15).move_to(RIGHT * 4.6 + DOWN * 0.05)
        clab = T("compare", 20, DIM).next_to(cmp_box, DOWN, 0.2)
        ta, qa_ = [], []
        slots_c = [cmp_box.get_center() + LEFT * 0.6 + UP * y for y in (0.9, -0.5)]
        slots_n = [cmp_box.get_center() + RIGHT * 0.6 + UP * y for y in (0.9, -0.5)]
        for i in range(2):
            src = users.get_right() + UP * (0.2 - 0.5 * i)
            a1, m1 = trip([src, cur[0].get_left(), cur[0].get_right(), slots_c[i]], BLUE,
                          shapes=[None, Dot(radius=0.12, color=GREEN), None, None], rt=2.4, r=0.1, keep=True)
            a2, m2 = trip([src, new[0].get_left(), new[0].get_right(), slots_n[i]], PURPLE,
                          shapes=[None, Dot(radius=0.12, color=GREEN if i == 0 else RED), None, None],
                          rt=2.4, r=0.1, keep=True)
            ta += [a1, a2]
        self.play(FadeIn(cmp_box), FadeIn(clab), run_time=0.4)
        self.play(LaggedStart(AnimationGroup(ta[0], ta[1]), AnimationGroup(ta[2], ta[3]), lag_ratio=0.45))
        self.until("compared side by side", lead=0.3)
        eq = T("=", 40, GREEN).move_to(cmp_box.get_center() + UP * 0.9)
        ne = T("≠", 40, RED).move_to(cmp_box.get_center() + DOWN * 0.5)
        self.play(FadeIn(eq), run_time=0.4)
        self.play(FadeIn(ne), run_time=0.4)
        reg = SurroundingRectangle(VGroup(ne, Dot(slots_c[1]), Dot(slots_n[1])), color=RED, buff=0.18,
                                   corner_radius=0.1)
        self.until("regression")
        rlab = T("regression", 20, RED).next_to(reg, DOWN, 0.15)
        self.play(Create(reg), FadeIn(rlab), run_time=0.7)
        self.finish()
        self.clear_all()

    # ---- 6. fixed checks ------------------------------------------------
    def s06_checks(self):
        self.start("s06_checks")
        ttl = T("How each answer is graded", 30, FG, "MEDIUM").to_edge(UP, buff=0.6)
        ans = VGroup(RoundedRectangle(corner_radius=0.12, width=1.5, height=1.0, stroke_color=FG, stroke_width=2,
                                      fill_color=FG, fill_opacity=0.06))
        ans.add(VGroup(*[Line(ORIGIN, RIGHT * (1.1 - k * 0.25), stroke_width=2, stroke_color=FG, stroke_opacity=0.7)
                         for k in range(3)]).arrange(DOWN, buff=0.16, aligned_edge=LEFT).move_to(ans[0]))
        ans.move_to(LEFT * 5.4 + DOWN * 0.3)
        alab = T("answer", 20, DIM).next_to(ans, DOWN, 0.2)
        self.play(FadeIn(ttl), FadeIn(ans), FadeIn(alab), run_time=0.8)
        panel = RoundedRectangle(corner_radius=0.2, width=3.6, height=3.6, stroke_color=BLUE, stroke_width=2.5,
                                 fill_color=BLUE, fill_opacity=0.05).move_to(LEFT * 1.4 + DOWN * 0.3)
        ptitle = VGroup(T("1", 26, BLUE, "SEMIBOLD"), T("Fixed checks", 24, FG, "MEDIUM")).arrange(RIGHT, buff=0.2)
        ptitle.next_to(panel.get_top(), DOWN, 0.3)
        items = ["format", "tool calls", "secrets", "personal data"]
        phrases = ["format", "tool calls", "leaked secrets", "personal data"]
        rows = VGroup()
        for it in items:
            box = RoundedRectangle(corner_radius=0.05, width=0.34, height=0.34, stroke_color=DIM, stroke_width=2)
            rows.add(VGroup(box, T(it, 22, FG).next_to(box, RIGHT, 0.25)))
        rows.arrange(DOWN, buff=0.28, aligned_edge=LEFT).next_to(ptitle, DOWN, 0.4).align_to(panel, LEFT).shift(RIGHT * 0.45)
        self.until("First come fixed checks")
        self.play(Create(panel), FadeIn(ptitle), run_time=0.8)
        self.play(LaggedStart(*[FadeIn(r) for r in rows], lag_ratio=0.15), run_time=0.8)
        self.play(ans.animate.scale(0.5).move_to(panel.get_left() + LEFT * 0.6), run_time=0.6)
        ticks = VGroup(*[tick(GREEN, 0.22).move_to(r[0]) for r in rows])
        for ph, tk in zip(phrases, ticks):
            self.until(ph, lead=0.05)
            self.play(Create(tk), run_time=0.35)
        self.until("Same input")
        again = ticks.copy()
        self.play(FadeOut(ticks, run_time=0.3))
        self.play(LaggedStart(*[Create(t) for t in again], lag_ratio=0.15), run_time=0.8)
        dl = T("deterministic", 20, BLUE).next_to(panel, DOWN, 0.2)
        self.play(FadeIn(dl), run_time=0.5)
        self.finish()
        self.check_grp = VGroup(panel, ptitle, rows, again, dl)
        self.ans = ans
        self.ttl = ttl
        self.alab = alab

    # ---- 7. judge -------------------------------------------------------
    def s07_judge(self):
        self.start("s07_judge")
        panel = RoundedRectangle(corner_radius=0.2, width=4.4, height=3.6, stroke_color=PURPLE, stroke_width=2.5,
                                 fill_color=PURPLE, fill_opacity=0.05).move_to(RIGHT * 3.4 + DOWN * 0.3)
        ptitle = VGroup(T("2", 26, PURPLE, "SEMIBOLD"), T("Judge model", 24, FG, "MEDIUM")).arrange(RIGHT, buff=0.2)
        ptitle.next_to(panel.get_top(), DOWN, 0.3)
        judge = model_icon(PURPLE, 0.8).next_to(ptitle, DOWN, 0.3)
        arr = Arrow(self.check_grp[0].get_right(), panel.get_left(), buff=0.1, stroke_width=3, color=DIM,
                    max_tip_length_to_length_ratio=0.25)
        self.until("a judge model")
        self.play(Create(panel), FadeIn(ptitle), FadeIn(judge, scale=0.8), GrowArrow(arr), run_time=1.0)
        votes = VGroup(*[Circle(0.22, stroke_color=DIM, stroke_width=3) for _ in range(3)]).arrange(RIGHT, buff=0.35)
        votes.next_to(judge, DOWN, 0.35)
        self.until("votes three times")
        self.play(FadeIn(votes), run_time=0.3)
        self.play(LaggedStart(*[v.animate.set_fill(GREEN, 0.9).set_stroke(GREEN) for v in votes], lag_ratio=0.4),
                  Rotate(judge[0], PI / 3), run_time=1.1)
        res = T("pass", 24, GREEN, "SEMIBOLD").next_to(panel, DOWN, 0.25)
        self.until("If all three")
        self.play(FadeIn(res, shift=UP * 0.1), run_time=0.4)
        self.until("If the votes split")
        self.play(FadeOut(res), *[v.animate.set_fill(opacity=0).set_stroke(DIM) for v in votes], run_time=0.4)
        cols = [GREEN, RED, GREEN]
        self.play(LaggedStart(*[v.animate.set_fill(c, 0.9).set_stroke(c) for v, c in zip(votes, cols)],
                              lag_ratio=0.4), Rotate(judge[0], PI / 3), run_time=1.0)
        split = SurroundingRectangle(votes, color=GOLD, buff=0.15, corner_radius=0.15)
        self.play(Create(split), run_time=0.4)
        self.until("does not pass")
        np_ = T("not a pass", 22, GOLD, "MEDIUM").next_to(panel, DOWN, 0.25)
        self.play(FadeIn(np_, shift=UP * 0.1), run_time=0.4)
        self.until("It goes to a person")
        who = person(GOLD, 0.9).move_to(RIGHT * 6.25 + DOWN * 0.3)
        a2 = Arrow(panel.get_right(), who.get_left(), buff=0.08, stroke_width=3, color=GOLD,
                   max_tip_length_to_length_ratio=0.4)
        self.play(GrowArrow(a2), FadeIn(who, shift=LEFT * 0.2), run_time=0.7)
        self.finish()
        self.clear_all()

    # ---- 8. calibration -------------------------------------------------
    def s08_calib(self):
        self.start("s08_calib")
        team = [1, 1, 0, 1, 1, 1, 0, 1, 1, 0, 1, 1, 1, 0, 1, 1, 1, 1, 0, 1]
        judge = list(team)
        flips = [2, 5, 9, 12, 15, 18, 7]
        for f in flips:
            judge[f] = 1 - judge[f]
        sq = lambda v: RoundedRectangle(corner_radius=0.06, width=0.4, height=0.4, stroke_width=0,
                                        fill_color=GREEN if v else RED, fill_opacity=0.85)
        trow = VGroup(*[sq(v) for v in team]).arrange(RIGHT, buff=0.08)
        jrow = VGroup(*[sq(v) for v in judge]).arrange(RIGHT, buff=0.08)
        rows = VGroup(trow, jrow).arrange(DOWN, buff=0.22).move_to(UP * 1.5 + RIGHT * 0.5)
        tl = T("your team", 20, DIM).next_to(trow, LEFT, 0.3)
        jl = T("judge", 20, PURPLE).next_to(jrow, LEFT, 0.3)
        self.until("measured against", lead=0.4)
        self.play(LaggedStart(*[FadeIn(s, shift=DOWN * 0.1) for s in trow], lag_ratio=0.05), FadeIn(tl), run_time=1.0)
        self.play(LaggedStart(*[FadeIn(s, shift=UP * 0.1) for s in jrow], lag_ratio=0.05), FadeIn(jl), run_time=1.0)
        miss = VGroup(*[SurroundingRectangle(jrow[f], color=FG, buff=0.04, stroke_width=2, corner_radius=0.08)
                        for f in flips])
        nl = NumberLine(x_range=[50, 100, 10], length=10, color=DIM, include_tip=False,
                        stroke_width=2).move_to(DOWN * 1.0 + RIGHT * 0.5)
        nums = VGroup(*[T(f"{v}%", 18, DIM).next_to(nl.n2p(v), DOWN, 0.2) for v in range(50, 101, 10)])
        thr = DashedLine(nl.n2p(90) + DOWN * 0.15, nl.n2p(90) + UP * 1.0, color=GOLD, stroke_width=3)
        thl = T("must reach 90%", 18, GOLD).next_to(thr, UP, 0.1)
        self.play(Create(miss), Create(nl), FadeIn(nums), run_time=0.8)
        pct = 65
        marker = Triangle(color=PURPLE, fill_opacity=1, stroke_width=0).scale(0.13).rotate(PI)
        marker.next_to(nl.n2p(pct), UP, 0.05)
        val = T(f"{pct}%", 26, PURPLE, "SEMIBOLD").next_to(marker, UP, 0.12)
        self.play(FadeIn(marker), FadeIn(val), Create(thr), FadeIn(thl), run_time=0.6)
        self.until("can only gate", lead=1.2)
        for k, f in enumerate(flips[:6]):
            pct += 5
            nv = T(f"{pct}%", 26, GREEN if pct >= 90 else PURPLE, "SEMIBOLD")
            judge[f] = team[f]
            self.play(jrow[f].animate.set_fill(GREEN if team[f] else RED), FadeOut(miss[k]),
                      marker.animate.next_to(nl.n2p(pct), UP, 0.05).set_color(GREEN if pct >= 90 else PURPLE),
                      Transform(val, nv.next_to(nl.n2p(pct), UP, 0.05 + marker.height + 0.12)), run_time=0.42)
        ok = VGroup(tick(GREEN, 0.25), T("judge may gate", 22, GREEN, "MEDIUM")).arrange(RIGHT, buff=0.2)
        ok.next_to(nl, DOWN, 0.65)
        self.play(thr.animate.set_color(GREEN), FadeIn(ok, shift=UP * 0.1), run_time=0.6)
        self.finish()
        self.clear_all()

    # ---- 9. verdict -----------------------------------------------------
    def s09_verdict(self):
        self.start("s09_verdict")
        base = Line(LEFT * 1.0, RIGHT * 1.0, color=DIM, stroke_width=2).move_to(LEFT * 4.3 + DOWN * 2.0)
        H = 3.6
        bar = Rectangle(width=1.1, height=0.01, stroke_width=0, fill_color=TEAL, fill_opacity=0.85)
        bar.move_to(base.get_center(), aligned_edge=DOWN)
        thr = DashedLine(base.get_left() + UP * H + LEFT * 0.3, base.get_right() + UP * H + RIGHT * 0.3,
                         color=GOLD, stroke_width=3)
        cfg = T("qa.yaml  min_pass_rate: 1.0", 18, GOLD, font=MONO).next_to(thr, UP, 0.15)
        blab = T("pass rate", 20, DIM).next_to(base, DOWN, 0.2)
        self.until("Fixed thresholds", lead=0.4)
        self.play(Create(base), FadeIn(blab), Create(thr), FadeIn(cfg), run_time=0.8)
        tgt = Rectangle(width=1.1, height=H * 0.94, stroke_width=0, fill_color=TEAL, fill_opacity=0.85)
        tgt.move_to(base.get_center(), aligned_edge=DOWN)
        pl = T("94%", 24, FG, "SEMIBOLD")
        self.play(Transform(bar, tgt), run_time=1.0)
        pl.next_to(bar, RIGHT, 0.2).align_to(bar, UP)
        self.play(FadeIn(pl), run_time=0.3)
        self.until("pass or fail")
        stamp = VGroup(RoundedRectangle(corner_radius=0.15, width=2.4, height=1.0, stroke_color=RED, stroke_width=4))
        stamp.add(T("FAIL", 40, RED, "BOLD").move_to(stamp[0]))
        stamp.move_to(LEFT * 0.9 + UP * 0.6)
        self.play(FadeIn(stamp, scale=1.3), bar.animate.set_fill(RED), run_time=0.5)
        self.until("No model can")
        lk = lock(RED, 0.9).next_to(stamp, UP, 0.15)
        m = model_icon(PURPLE, 0.6).move_to(LEFT * 0.9 + DOWN * 1.7)
        push = Arrow(m.get_top(), stamp.get_bottom(), buff=0.12, stroke_width=3, color=PURPLE,
                     max_tip_length_to_length_ratio=0.25)
        self.play(FadeIn(m), GrowArrow(push), FadeIn(lk), run_time=0.7)
        x = xmark(RED, 0.45).move_to(push.get_center())
        self.play(Create(x), push.animate.set_opacity(0.3), m.animate.set_opacity(0.4), run_time=0.5)
        # merge diagram
        self.until("a fail blocks the merge", lead=0.6)
        y0 = -1.2
        mainl = Line(RIGHT * 1.6 + UP * y0, RIGHT * 6.6 + UP * y0, color=DIM, stroke_width=4)
        mains = VGroup(*[Dot(RIGHT * x + UP * y0, radius=0.12, color=DIM) for x in (2.0, 3.2, 6.2)])
        br = VMobject(stroke_color=GOLD, stroke_width=4).set_points_smoothly(
            [RIGHT * 3.2 + UP * y0, RIGHT * 3.9 + UP * (y0 + 1.1), RIGHT * 4.8 + UP * (y0 + 1.4)])
        bd = VGroup(*[Dot(p, radius=0.12, color=GOLD) for p in (RIGHT * 4.1 + UP * (y0 + 1.22), RIGHT * 4.8 + UP * (y0 + 1.4))])
        mlab = T("main", 18, DIM).next_to(mainl, DOWN, 0.2).align_to(mainl, LEFT)
        clab = T("your change", 18, GOLD).next_to(bd[1], UP, 0.2)
        self.play(Create(mainl), FadeIn(mains), FadeIn(mlab), Create(br), FadeIn(bd), FadeIn(clab), run_time=0.8)
        mpath = Arrow(bd[1].get_center(), RIGHT * 5.9 + UP * (y0 + 0.15), buff=0.15, stroke_width=4, color=GOLD,
                      max_tip_length_to_length_ratio=0.2)
        self.play(GrowArrow(mpath), run_time=0.5)
        wall = Line(UP * 0.45, DOWN * 0.45, color=RED, stroke_width=10).move_to(mpath.get_center()).rotate(PI / 4)
        self.play(Create(wall), mpath.animate.set_color(RED).set_opacity(0.5), run_time=0.4)
        blk = T("merge blocked", 20, RED, "MEDIUM").next_to(mainl, DOWN, 0.25).align_to(mainl, RIGHT)
        self.play(FadeIn(blk), run_time=0.4)
        self.finish()
        self.clear_all()

    # ---- 10. extras -----------------------------------------------------
    def s10_extras(self):
        self.start("s10_extras")
        panels = VGroup(*[RoundedRectangle(corner_radius=0.2, width=3.9, height=3.9, stroke_color=FAINT,
                                           stroke_width=2.5, fill_color=FAINT, fill_opacity=0.12) for _ in range(3)])
        panels.arrange(RIGHT, buff=0.4).shift(DOWN * 0.2)
        titles = VGroup(*[T(s, 24, FG, "MEDIUM").next_to(p.get_top(), DOWN, 0.3)
                          for s, p in zip(["Triage agent", "Dashboard", "Cost cap"], panels)])
        # triage
        self.until("a triage agent", lead=0.4)
        self.play(Create(panels[0]), FadeIn(titles[0]), run_time=0.6)
        p = panels[0]
        fails = VGroup(*[VGroup(xmark(RED, 0.18), Line(ORIGIN, RIGHT * 0.9, stroke_color=DIM, stroke_width=3))
                         .arrange(RIGHT, buff=0.15) for _ in range(3)]).arrange(DOWN, buff=0.35)
        fails.move_to(p.get_center() + LEFT * 0.85 + DOWN * 0.15)
        self.play(FadeIn(fails), run_time=0.4)
        rerun = Arc(radius=0.22, start_angle=0.3, angle=TAU - 0.9, stroke_color=BLUE, stroke_width=3).add_tip(
            tip_length=0.12, tip_width=0.12)
        rerun.move_to(p.get_center() + DOWN * 0.15 + RIGHT * 0.05)
        self.play(Rotate(rerun, -TAU, run_time=0.8), FadeIn(rerun, run_time=0.2))
        self.until("labels the likely cause", lead=0.2)
        labs = VGroup(pill("real bug", RED, 16), pill("flaky", GOLD, 16), pill("test defect", BLUE, 16))
        for lb, f in zip(labs, fails):
            lb.next_to(f, RIGHT, 0.75)
        self.play(FadeOut(rerun), LaggedStart(*[FadeIn(lb, shift=LEFT * 0.15) for lb in labs], lag_ratio=0.3),
                  run_time=0.9)
        self.until("cannot change a verdict")
        lk = VGroup(lock(DIM, 0.55), T("verdicts locked", 16, DIM)).arrange(RIGHT, buff=0.15)
        lk.next_to(p.get_bottom(), UP, 0.25)
        self.play(FadeIn(lk), run_time=0.5)
        # dashboard
        self.until("A dashboard", lead=0.3)
        p = panels[1]
        self.play(Create(p), FadeIn(titles[1]), run_time=0.5)
        ax = VGroup(Line(ORIGIN, RIGHT * 2.8), Line(ORIGIN, UP * 2.0)).set_stroke(FAINT, 2)
        ax.move_to(p.get_center() + DOWN * 0.3)
        o = ax[0].get_start()
        ys = [0.5, 0.8, 0.7, 1.1, 1.0, 1.4, 1.65]
        pts = [o + RIGHT * (0.2 + i * 0.42) + UP * y for i, y in enumerate(ys)]
        curve = VMobject(stroke_color=TEAL, stroke_width=4).set_points_as_corners(pts)
        dots = VGroup(*[Dot(pt, radius=0.06, color=TEAL) for pt in pts])
        self.play(Create(ax), run_time=0.3)
        self.play(Create(curve), LaggedStart(*[FadeIn(d) for d in dots], lag_ratio=0.2), run_time=1.2)
        # cost cap
        self.until("a cost cap", lead=0.3)
        p = panels[2]
        self.play(Create(p), FadeIn(titles[2]), run_time=0.5)
        track = RoundedRectangle(corner_radius=0.12, width=3.0, height=0.45, stroke_color=DIM, stroke_width=2)
        track.move_to(p.get_center() + DOWN * 0.1)
        cap_x = track.get_left()[0] + 2.3
        cap = DashedLine([cap_x, track.get_top()[1] + 0.35, 0], [cap_x, track.get_bottom()[1] - 0.35, 0],
                         color=GOLD, stroke_width=3)
        caplab = T("budget", 18, GOLD).next_to(cap, UP, 0.1)
        fill = Rectangle(width=0.01, height=0.33, stroke_width=0, fill_color=TEAL, fill_opacity=0.9)
        fill.move_to(track.get_left() + RIGHT * 0.06, aligned_edge=LEFT)
        self.play(Create(track), Create(cap), FadeIn(caplab), run_time=0.5)
        self.add(fill)
        tf = Rectangle(width=cap_x - track.get_left()[0] - 0.06, height=0.33, stroke_width=0, fill_color=GOLD,
                       fill_opacity=0.9).move_to(track.get_left() + RIGHT * 0.06, aligned_edge=LEFT)
        self.play(Transform(fill, tf), run_time=1.4, rate_func=linear)
        stop = VGroup(Square(0.26, stroke_width=0, fill_color=RED, fill_opacity=1),
                      T("run stops", 18, RED, "MEDIUM")).arrange(RIGHT, buff=0.15).next_to(track, DOWN, 0.45)
        self.play(FadeIn(stop, scale=1.2), run_time=0.4)
        self.finish()
        self.clear_all()

    # ---- 11. live test --------------------------------------------------
    def s11_live(self):
        self.start("s11_live")
        ttl = VGroup(T("Live test", 30, FG, "SEMIBOLD"),
                     T("help-desk bot on Claude Haiku", 24, DIM)).arrange(DOWN, buff=0.15).to_edge(UP, buff=0.55)
        self.play(FadeIn(ttl, shift=DOWN * 0.15), run_time=0.8)
        self.until("cost about one dollar", lead=0.6)
        tracker = ValueTracker(0)
        cost = always_redraw(lambda: T(f"${tracker.get_value():.2f}", 64, TEAL, "SEMIBOLD").move_to(LEFT * 4.2 + UP * 1.0))
        clab = T("full run, all gates", 20, DIM).move_to(LEFT * 4.2 + UP * 0.25)
        self.add(cost)
        self.play(FadeIn(clab), tracker.animate.set_value(1.0), run_time=1.2)
        self.until("three real bugs")
        bugs = T("3", 64, RED, "SEMIBOLD").move_to(LEFT * 4.2 + DOWN * 1.1)
        blab = T("real bugs found", 20, DIM).next_to(bugs, DOWN, 0.15)
        self.play(FadeIn(bugs, scale=1.2), FadeIn(blab), run_time=0.6)
        self.until("blocked a prompt change", lead=0.3)
        bub = lambda: RoundedRectangle(corner_radius=0.12, width=0.75, height=0.5, stroke_color=DIM, stroke_width=2,
                                       fill_color=DIM, fill_opacity=0.1)
        grid = VGroup(*[bub() for _ in range(20)]).arrange_in_grid(4, 5, buff=(0.22, 0.22)).move_to(RIGHT * 2.4 + UP * 0.1)
        self.play(LaggedStart(*[FadeIn(b, scale=0.8) for b in grid], lag_ratio=0.03), run_time=0.8)
        self.until("made up facts", lead=0.3)
        bad = [0, 3, 4, 7, 9, 12, 13, 16, 18]
        self.play(LaggedStart(*[grid[i].animate.set_stroke(RED).set_fill(RED, 0.45) for i in bad], lag_ratio=0.15),
                  run_time=1.4)
        cnt = T("9 of 20 conversations made up facts", 22, RED).next_to(grid, DOWN, 0.35)
        self.play(FadeIn(cnt), run_time=0.4)
        stamp = VGroup(RoundedRectangle(corner_radius=0.15, width=3.6, height=1.0, stroke_color=RED, stroke_width=5,
                                        fill_color=BG, fill_opacity=0.85))
        stamp.add(T("BLOCKED", 40, RED, "BOLD").move_to(stamp[0]))
        stamp.move_to(grid).rotate(0.12)
        self.play(FadeIn(stamp, scale=1.4), run_time=0.5)
        self.finish()
        self.clear_all()


    # ---- 11b. enterprise features (v0.2.0) -------------------------------
    def s11b_enterprise(self):
        self.start("s11b_enterprise")
        ttl = VGroup(T("Version 2", 30, FG, "SEMIBOLD"), T("what enterprise buyers asked for", 22, DIM)
                     ).arrange(DOWN, buff=0.12).to_edge(UP, buff=0.45)
        self.play(FadeIn(ttl, shift=DOWN * 0.15), run_time=0.7)

        def tile(title, sub, c):
            box = RoundedRectangle(corner_radius=0.2, width=4.1, height=2.35, stroke_color=c, stroke_width=2.5,
                                   fill_color=c, fill_opacity=0.08)
            t = T(title, 24, FG, "MEDIUM").next_to(box.get_top(), DOWN, 0.25)
            s = T(sub, 17, DIM).next_to(box.get_bottom(), UP, 0.25)
            if s.width > box.width - 0.45:
                s.scale_to_fit_width(box.width - 0.45)
            return VGroup(box, t, s)
        tiles = [tile("Model swap check", "same quality, lower cost", TEAL),
                 tile("Evidence pack", "OWASP · ATLAS · NIST · ISO · EU AI Act", GOLD),
                 tile("Label real answers", "people vs grader agreement", BLUE),
                 tile("Google sign-in", "viewer · reviewer · admin", PURPLE),
                 tile("Production monitor", "graded every hour", GREEN),
                 tile("Auto tickets", "GitHub Issues or Jira", RED)]
        grid = VGroup(*tiles).arrange_in_grid(2, 3, buff=(0.35, 0.35)).shift(DOWN * 0.55)
        for t in tiles:
            t[1].next_to(t[0].get_top(), DOWN, 0.25)
            t[2].next_to(t[0].get_bottom(), UP, 0.25)

        def show(i, extra):
            self.play(FadeIn(tiles[i][0], scale=0.95), FadeIn(tiles[i][1]), run_time=0.5)
            self.play(*extra, FadeIn(tiles[i][2]), run_time=0.7)

        # model swap: two bars, the cheaper one shrinks
        self.until("A model swap check", lead=0.3)
        c = tiles[0][0].get_center()
        b1 = Rectangle(width=2.6, height=0.28, stroke_width=0, fill_color=DIM, fill_opacity=0.7).move_to(c + UP * 0.15)
        b2 = Rectangle(width=2.6, height=0.28, stroke_width=0, fill_color=TEAL, fill_opacity=0.9).move_to(c + DOWN * 0.3)
        show(0, [FadeIn(b1), FadeIn(b2)])
        self.play(b2.animate.stretch_to_fit_width(0.5).align_to(b1, LEFT), run_time=0.8)
        # evidence pack: document with ticks
        self.until("An evidence pack", lead=0.3)
        c = tiles[1][0].get_center()
        doc = doc_icon(GOLD, 0.75).move_to(c + LEFT * 0.6 + UP * 0.05)
        ticks = VGroup(*[tick(GREEN, 0.16) for _ in range(3)]).arrange(DOWN, buff=0.12).next_to(doc, RIGHT, 0.35)
        show(1, [FadeIn(doc), LaggedStart(*[FadeIn(x) for x in ticks], lag_ratio=0.25)])
        # labeling: person + model with check marks
        self.until("Reviewers label", lead=0.3)
        c = tiles[2][0].get_center()
        pp = person(GOLD, 0.6).move_to(c + LEFT * 0.7 + UP * 0.05)
        mm = model_icon(BLUE, 0.6).move_to(c + RIGHT * 0.7 + UP * 0.05)
        eq = T("=", 34, FG).move_to(c + UP * 0.05)
        show(2, [FadeIn(pp), FadeIn(mm), FadeIn(eq)])
        # sign-in: lock and three role pills
        self.until("People sign in", lead=0.3)
        c = tiles[3][0].get_center()
        lk = lock(PURPLE, 0.7).move_to(c + LEFT * 1.2 + UP * 0.05)
        roles = VGroup(pill("viewer", DIM, 15), pill("reviewer", BLUE, 15), pill("admin", GOLD, 15)
                       ).arrange(DOWN, buff=0.06)
        roles.scale_to_fit_height(0.95).move_to(c + RIGHT * 0.45 + UP * 0.02)
        lk.move_to(c + LEFT * 0.9 + UP * 0.02)
        show(3, [FadeIn(lk), LaggedStart(*[FadeIn(r) for r in roles], lag_ratio=0.2)])
        # monitor: pulse line that dips
        self.until("a production monitor", lead=0.3)
        c = tiles[4][0].get_center()
        xs = [-1.4, -1.0, -0.6, -0.2, 0.2, 0.6, 1.0, 1.4]
        ys = [0.25, 0.3, 0.22, 0.32, 0.28, -0.25, -0.3, -0.28]
        pts = [c + RIGHT * x + UP * (y + 0.05) for x, y in zip(xs, ys)]
        line = VMobject(stroke_color=GREEN, stroke_width=4).set_points_as_corners(pts)
        show(4, [Create(line)])
        # tickets
        self.until("opens a ticket", lead=0.3)
        c = tiles[5][0].get_center()
        tk = VGroup(RoundedRectangle(corner_radius=0.08, width=1.6, height=0.9, stroke_color=RED, stroke_width=2.5),
                    T("#142", 22, RED, "MEDIUM")).move_to(c + UP * 0.05)
        tk[1].move_to(tk[0])
        self.play(line.animate.set_stroke(RED), run_time=0.3)
        show(5, [FadeIn(tk, shift=UP * 0.2)])
        self.finish()
        self.clear_all()

    # ---- 12. close ------------------------------------------------------
    def s12_close(self):
        self.start("s12_close")
        gates = gate_row(1.6, 0.4).shift(DOWN * 1.0)
        who = person(GOLD, 1.1).move_to(UP * 2.0)
        wl = T("people define a good answer", 20, GOLD).next_to(who, RIGHT, 0.3)
        lines = VGroup(*[DashedLine(who.get_bottom(), g.get_top(), stroke_width=2, color=GOLD, dash_length=0.08)
                         for g in gates])
        self.play(LaggedStart(*[FadeIn(g, shift=UP * 0.2) for g in gates], lag_ratio=0.15),
                  FadeIn(who), FadeIn(wl), run_time=1.0)
        self.play(LaggedStart(*[Create(l) for l in lines], lag_ratio=0.1), run_time=0.8)
        self.until("aiqa does the testing", lead=0.3)
        self.play(FadeOut(VGroup(gates, who, wl, lines)), run_time=0.6)
        title = T("aiqa", 120, FG, "SEMIBOLD").shift(UP * 0.3)
        sub = T("Every change, every time.", 30, DIM).next_to(title, DOWN, 0.4)
        self.play(Write(title), run_time=1.2)
        self.until("Every change")
        self.play(FadeIn(sub, shift=UP * 0.15), run_time=0.8)
        self.finish(extra=1.8)
        self.play(FadeOut(title), FadeOut(sub), run_time=1.0)
