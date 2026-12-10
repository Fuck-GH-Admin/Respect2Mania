import unittest
from collections import defaultdict
from dataclasses import replace
from types import SimpleNamespace

from PIL import Image

from chart_clock import ChartClock
from converter import SIDE_TRACKS, TRACKS
from gear_fog import FogBirths, integrated_curve
from gear_health import HP_DAMAGE, HP_FULL, HP_RECOVER, HealthGauge
from judgement import JUDGEMENT_FPS, bake_judgements
from muse_dash import ButtonClip, SharedButton
from preview_demo import (
    Cue, DEMO_BREAK_DAMAGE, DEMO_CLOCK, DEMO_MAX_RECOVERY, FEVER_FULL_TAPS, HoldEnding, SCROLL_UNITS_PER_SECOND,
    TimingInput, cues, frame_at, record_health,
    side_warnings, timing_inputs,
)
from result_rank import ResultFill, ResultRing
from source_preview import (
    SIDE_NOTE_GREEN, SIDE_PANEL_STEP, BeatOpacity, Clip, IDENTITY, Layer, Node, Scene, Sprite, SpriteMask,
    Texture, decode_clip, masked_layers, slice_rects,
)
from unity_curves import sample
from timing import TimingTier, timing_scale


def key(time, value, incoming=0, outgoing=0):
    return {"time": time, "value": value, "inSlope": incoming, "outSlope": outgoing}


class UnityCurveTest(unittest.TestCase):
    def test_preserves_outgoing_tangent_and_step_transitions(self):
        points = [key(0,0,outgoing=4),key(1,1)]
        self.assertAlmostEqual(sample(points,.5),1)
        self.assertEqual(sample(points,.5,step=True),0)
        self.assertEqual(sample(points,1,step=True),1)

    def test_weighted_interpolation_uses_the_time_control_points(self):
        points = [{**key(0,0,outgoing=2),"weightedMode":2,"outWeight":.25}, key(1,1)]
        self.assertGreater(sample(points,.5),.5)
        self.assertLess(sample(points,.5),1)

    def test_fog_velocity_integral_respects_slopes_and_constant_curve_tails(self):
        points = (key(.25,1,outgoing=2),key(.75,2,incoming=2))
        self.assertAlmostEqual(integrated_curve(points,.125),.125)
        self.assertAlmostEqual(integrated_curve(points,.5),.5625)
        self.assertAlmostEqual(integrated_curve(points,1),1.5)


class JudgementExportTest(unittest.TestCase):
    def test_numbered_frames_preserve_mask_and_tint_and_leave_static_results_as_png(self):
        image = Image.new("RGBA", (12, 8), "white")
        mask = Layer(0, IDENTITY, Image.new("RGBA", (6, 8), "white"), 0, 8, 6, 8, 1)
        sprite = Layer(1, IDENTITY, image, 0, 8, 12, 8, 1, mask_mode=1, masks=(mask,))

        def layers(time):
            if .1 < time < .9:
                tint = (255, 0, 0) if time < .5 else (0, 0, 255)
                return (replace(sprite, tint=tint),)
            return ()

        animated = SimpleNamespace(duration=1, speed=1, layers=layers)
        static = SimpleNamespace(duration=1, speed=1, layers=lambda _: (sprite,))
        exported = bake_judgements({"max": animated, "max100": static})
        self.assertEqual(set(exported), {"300g"})
        effect = exported["300g"]
        self.assertEqual(effect.fps, JUDGEMENT_FPS)
        self.assertEqual(len(effect.frames), 5)
        self.assertTrue(all(frame.size == (16, 12) for frame in effect.frames))
        self.assertEqual(effect.frames[0].getpixel((4, 6)), (255, 0, 0, 255))
        self.assertEqual(effect.frames[-1].getpixel((4, 6)), (0, 0, 255, 255))
        self.assertTrue(all(frame.getbbox() == (2, 2, 8, 10) for frame in effect.frames))


class ResultRingTest(unittest.TestCase):
    def test_result_sectors_play_in_order_and_rate_continues_after_the_ring(self):
        keys = (key(0, 0, outgoing=1), key(1, 1, incoming=1))
        fill = ResultFill(.5, keys)
        ring = ResultRing(fill, fill, fill)
        self.assertEqual(ring.reveal((2, 1, 1), .2), (0, 0, 0, 0))
        self.assertEqual(ring.reveal((2, 1, 1), .5), (.5, 0, 0, 0))
        disc, perfect, other, rate = ring.reveal((2, 1, 1), 1.1)
        self.assertEqual((disc, other), (1, 0))
        self.assertAlmostEqual(perfect, .245)
        self.assertGreater(rate, 0)
        disc, perfect, other, rate = ring.reveal((2, 1, 1), 1.9)
        self.assertEqual((disc, perfect, other), (1, .5, .25))
        self.assertLess(rate, 1)
        self.assertEqual(ring.reveal((2, 1, 1), 3), (1, .5, .25, 1))

    def test_score_starts_after_ring_and_reveals_rank_one_second_later(self):
        keys = (key(0, 0, outgoing=1), key(1, 1, incoming=1))
        fill = ResultFill(.5, keys)
        ring = ResultRing(fill, fill, fill)
        counts = (5, 3, 2)
        self.assertAlmostEqual(ring.score_start(counts), 2.1928571429)
        self.assertAlmostEqual(ring.rank_start(counts), 3.1928571429)
        self.assertEqual(ring.score_progress(counts, 2.1), 0)
        self.assertLess(ring.reveal(counts, 2.3)[-1], 1)
        self.assertAlmostEqual(ring.score_progress(counts, ring.score_start(counts) + .5), .75)
        self.assertEqual(ring.score_progress(counts, 3.2), 1)
        self.assertAlmostEqual(ring.score_start((10, 0, 0)), 2.4785714286)


class FogBirthTest(unittest.TestCase):
    def test_seek_replay_preserves_source_seed_and_concurrent_particle_limit(self):
        emitter = FogBirths(1111302400,50,60,(1.5,2))
        first = tuple(emitter.at(.08))
        self.assertEqual(len(first),4)
        self.assertLessEqual(len(emitter.at(3)),60)
        self.assertEqual(tuple(emitter.at(.08)),first)
        self.assertFalse(emitter.at(0))


class SourceLayersTest(unittest.TestCase):
    def setUp(self):
        self.texture = Texture(Image.new("RGBA", (4,4), "white"),.5,.5,1,(0,0,0,0))

    def test_beat_opacity_uses_the_original_phase_and_idle_value(self):
        phases = (0,.25,.5,.75,1)
        profiles = ((0,.25,.5,.75,0),(1,.75,.5,.25,1),
                    (0,.5,1,.5,0),(1,.5,0,.5,1))
        for mode,profile in enumerate(profiles):
            for rate in (.5,2,4):
                opacity = BeatOpacity(rate,mode,.8)
                with self.subTest(mode=mode, rate=rate):
                    self.assertEqual(opacity.sample(None),.8)
                    self.assertEqual(tuple(opacity.sample(p/rate) for p in phases),profile)

    def test_beat_opacity_replaces_renderer_alpha_on_the_bound_sprite(self):
        light = Sprite(self.texture,1,4,4,.6,(),0,False,True,beat_opacity=BeatOpacity(4,0,.8))
        art = Sprite(self.texture,2,4,4,.9,(),0,False,False)
        node = Node(("Gear",),None,0,0,1,1,0,True,(light,art),())
        scene = Scene((node,),())
        self.assertEqual([layer.alpha for layer in scene.layers()],[.8,.9])
        self.assertEqual([layer.alpha for layer in scene.layers(measure=.125)],[.5,.9])
        self.assertEqual([layer.alpha for layer in scene.layers(measure=.25)],[.9])

    def test_beat_opacity_resumes_after_the_fever_clip_releases_it(self):
        light = Sprite(self.texture,1,4,4,1,(),0,False,True,beat_opacity=BeatOpacity(4,1,1))
        node = Node(("Light",),None,0,0,1,1,0,True,(light,),())
        clip = Clip(((0,"m_alpha",[key(0,1),key(1,0)]),),1,False,("fever",0))
        scene = Scene((node,),(clip,))
        self.assertEqual(scene.layers(fever=(True,.5),measure=.0625)[0].alpha,.5)
        self.assertEqual(scene.layers(fever=(True,1.1),measure=.0625)[0].alpha,.75)
        self.assertEqual(scene.layers(fever=(True,1.1)),[])

    def test_gear_transparency_fades_cover_then_background_from_native_bindings(self):
        background = Sprite(self.texture,1,4,4,.8,(),0,False,False,gear_backdrop="background")
        cover = Sprite(self.texture,2,4,4,0,(),0,False,False,tint=(0,0,0),gear_backdrop="cover")
        art = Sprite(self.texture,3,4,4,.9,(),0,False,False)
        node = Node(("Gear",),None,0,0,1,1,0,True,(background,cover,art),())
        scene = Scene((node,),())
        self.assertEqual([layer.alpha for layer in scene.layers()],[.8,.9])
        for value,expected in ((0,[1,1,.9]),(.25,[1,.5,.9]),(.5,[1,.9]),(.75,[.5,.9]),(1,[.9])):
            layers = scene.layers(gear_transparency=value)
            self.assertEqual([layer.alpha for layer in layers],expected)
            self.assertEqual(layers[-1],scene.layers()[-1])

    def test_side_warning_moves_the_panel_independently_of_the_light(self):
        trigger = ("side_warning",2)
        art = Sprite(self.texture,290,4,4,1,(),0,False,False)
        gate = Node(("Guide",),None,0,50,1.2,1.2,0,True,(),(),event_gate=trigger)
        panel = Node(("Guide","Panel"),0,0,0,1,1,0,True,(art,),(),warning_part="panel")
        light = Node(("Guide","Light"),0,0,0,1,1,0,True,(art,),(),warning_part="light")
        clip = Clip(((1,"m_alpha",[key(0,1),key(1,1)]),),1,False,trigger)
        scene = Scene((gate,panel,light),(clip,))
        moved = scene.layers(side_warnings={2:.5},side_panel_position=-4)
        self.assertEqual([layer.matrix[5] for layer in moved],[50-4*SIDE_PANEL_STEP,50])
        self.assertEqual(scene.layers(side_warnings={2:.5},side_alarm="light"),[moved[1]])
        self.assertEqual(scene.layers(side_warnings={2:.5},side_alarm="off"),[])

    def test_trigger_presets_use_original_sprites_and_custom_uses_white(self):
        red = Texture(Image.new("RGBA",(4,4),"red"),.5,.5,1,(0,0,0,0))
        blue = Texture(Image.new("RGBA",(4,4),"blue"),.5,.5,1,(0,0,0,0))
        art = Sprite(red,200,4,4,1,(),0,False,False,palette={"blue":blue,"custom":self.texture})
        self.assertIs(art.layer(IDENTITY,0,note_color="blue").image,blue.image)
        colored = art.layer(IDENTITY,0,note_color=SIDE_NOTE_GREEN)
        self.assertIs(colored.image,self.texture.image)
        self.assertEqual(colored.tint,SIDE_NOTE_GREEN)

    def test_inside_mask_uses_only_the_selected_sorting_range(self):
        mask = SpriteMask(self.texture,513,514)
        shape = mask.place(IDENTITY)
        inside = Layer(514,IDENTITY,self.texture.image,0,0,4,4,1,mask_mode=1)
        outside_range = Layer(513,IDENTITY,self.texture.image,0,0,4,4,1,mask_mode=1)
        layers = list(masked_layers([inside,outside_range],[(mask,shape)]))
        self.assertEqual(len(layers),1)
        self.assertEqual(layers[0].masks,(shape,))

    def test_release_pose_stays_visible_until_its_own_clip_ends(self):
        art = Sprite(self.texture,200,4,4,1,(),0,False,False)
        node = Node(("Pressed",),None,0,0,1,1,0,False,(art,),(),(3,"press"))
        clip = Clip(((0,"m_alpha",[key(0,1),key(.2,0)]),),.2,False,("release",3))
        scene = Scene((node,), (clip,))
        self.assertEqual(scene.layers(),[])
        self.assertEqual(len(scene.layers(pressed=3)),1)
        fading, = scene.layers(released=3,release_time=.1)
        self.assertAlmostEqual(fading.alpha,.5)
        self.assertEqual(scene.layers(released=3,release_time=.2),[])

    def test_multiple_keys_keep_their_individual_animation_age(self):
        art = Sprite(self.texture,200,4,4,1,(),0,False,False)
        first = Node(("Left",),None,0,0,1,1,0,False,(art,),(),(3,"press"))
        second = Node(("Right",),None,0,0,1,1,0,False,(art,),(),(4,"press"))
        scene = Scene((first,second),(
            Clip(((0,"m_alpha",[key(0,1),key(1,0)]),),1,False,("release",3)),
            Clip(((1,"m_alpha",[key(0,0),key(1,1)]),),1,False,("press",4)),
        ))
        left,right = scene.layers(keys={3:("release",.5),4:("press",1)})
        self.assertAlmostEqual(left.alpha,.5)
        self.assertEqual(right.alpha,1)

    def test_sliced_hold_keeps_fixed_caps_and_uses_the_song_phase(self):
        idle = Texture(self.texture.image,.5,0,1,(1,1,1,1))
        lit = Texture(Image.new("RGBA",(4,4),"red"),.5,0,1,idle.border)
        tail = Sprite(idle,200,4,4,1,(idle,lit),20,False,False,tail_minimum=4,beats_per_measure=2)
        before = tail.layer(IDENTITY,1,tail_span=18,measure=.125)
        after = tail.layer(IDENTITY,1,tail_span=8,measure=.375)
        self.assertIs(before.image,idle.image)
        self.assertIs(after.image,lit.image)
        self.assertEqual((before.height,after.height),(18,8))
        self.assertEqual(tail.layer(IDENTITY,1,tail_span=2,measure=.5).height,4)
        self.assertIs(tail.layer(IDENTITY,1,tail_span=5,measure=.5).image,idle.image)
        self.assertEqual(tail.layer((1,0,0,2,0,0),1,tail_span=8).height,8)
        before_rects = list(slice_rects(before.image,before.width,before.height,*before.slices))
        after_rects = list(slice_rects(after.image,after.width,after.height,*after.slices))
        self.assertEqual(before_rects[0],after_rects[0])
        self.assertEqual(before_rects[2][1][-1],after_rects[2][1][-1])

    def test_gear_uses_the_clip_and_sprite_frames_for_the_triggered_result(self):
        alternate = Texture(Image.new("RGBA",(4,4),"red"),.5,.5,1,(0,0,0,0))
        trigger = ("judgement","break")
        art = Sprite(self.texture,200,4,4,1,(alternate,),2,False,False,frame_trigger=trigger)
        node = Node(("React",),None,0,0,1,1,0,True,(art,),())
        scene = Scene((node,),(Clip(((0,"m_alpha",[key(0,1),key(.5,.5)]),),.5,False,trigger),))
        self.assertTrue(scene.has_trigger("judgement"))
        regular, = scene.layers(judgement=("max",.25))
        active, = scene.layers(judgement=("break",.25))
        expired, = scene.layers(judgement=("break",.6))
        self.assertEqual(regular,expired)
        self.assertAlmostEqual(active.alpha,.75)
        self.assertIs(active.image,alternate.image)

    def test_gear_key_beam_animates_the_sliced_renderer_height(self):
        art = Sprite(self.texture,200,4,4,1,(),0,False,False,draw_mode=1)
        node = Node(("Beam",),None,0,0,1,1,0,True,(art,),(),(3,"press"))
        clip = Clip(((0,"m_Size.y",[key(0,0),key(1,16)]),),1,False,("press",3))
        scene = Scene((node,),(clip,))
        self.assertEqual(scene.layers(pressed=3,held_time=0),[])
        mid, = scene.layers(pressed=3,held_time=.5)
        self.assertEqual((mid.width,mid.height,mid.top),(4,8,4))
        self.assertEqual(mid.slices,(self.texture.border,self.texture.units))

    def test_gear_button_loop_does_not_replace_the_beam_animation(self):
        beam = Sprite(self.texture,199,4,4,1,(),0,False,False,draw_mode=1)
        button = Sprite(self.texture,200,4,4,1,(),0,False,False)
        scene = Scene((
            Node(("Button",),None,0,0,1,1,0,False,(button,),(),(3,"press"),11),
            Node(("Beam",),None,0,0,1,1,0,False,(beam,),(),(3,"press"),12),
        ),(
            Clip(((0,"m_alpha",[key(0,.25),key(.1,1)]),),.1,False,("press",3),11),
            Clip(((0,"m_alpha",[key(0,.5),key(.3,.5)]),),.3,True,("hold",3),11),
            Clip(((1,"m_Size.y",[key(0,2),key(.4,200)]),),.4,False,("press",3),12),
        ))
        lit,ray = scene.layers(pressed=3,held_time=.42)
        self.assertAlmostEqual(lit.alpha,.5)
        self.assertEqual(ray.height,200)

    def test_gear_beat_clips_and_sprite_sequences_follow_measure_phase(self):
        changed = Texture(Image.new("RGBA",(4,4),"red"),.5,.5,1,(0,0,0,0))
        art = Sprite(self.texture,1,4,4,1,(self.texture,changed),10,False,False,
                     beats_per_measure=2,frames_automatic=False)
        node = Node(("BeatArt",),None,0,0,1,1,0,True,(art,),())
        clip = Clip(((0,"m_alpha",[key(0,1),key(2,0)]),),2,False,
                    beats_per_measure=2,automatic=False)
        scene = Scene((node,),(clip,))
        idle, = scene.layers(4)
        middle, = scene.layers(4,measure=.25)
        repeated, = scene.layers(37,measure=.75)
        self.assertIs(idle.image,self.texture.image)
        self.assertIs(middle.image,changed.image)
        self.assertAlmostEqual(middle.alpha,.5)
        self.assertEqual(middle,repeated)

    def test_colour_curves_override_the_renderers_serialized_black_channels(self):
        art = Sprite(self.texture,1,4,4,1,(),0,False,False,tint=(0,0,0))
        node = Node(("Light",),None,0,0,1,1,0,True,(art,),())
        scene = Scene((node,),(Clip((
            (0,"m_Color.r",[key(0,0),key(1,1)]),
            (0,"m_Color.b",[key(0,1),key(1,1)]),
        ),1,False,beats_per_measure=1,automatic=False),))
        idle, = scene.layers()
        lit, = scene.layers(measure=.5)
        self.assertEqual(idle.tint,(0,0,0))
        self.assertEqual(lit.tint,(128,0,255))
        self.assertIs(lit.image,idle.image)

    def test_color_component_and_material_opacity_use_separate_bindings(self):
        art = Sprite(self.texture,1,4,4,1,(),0,False,True,tint=(0,255,255))
        node = Node(("Light",),None,0,0,1,1,0,True,(art,),())
        data = {"m_FloatCurves": [
            {"attribute": prop, "path": "", "curve": {"m_Curve": [key(0,value)]}}
            for prop, value in (("m_color.r",.6),("m_color.a",.4),("material._Alpha",.5))
        ]}
        with_component = decode_clip(data,("Light",),{("Light",): 0},None,color_nodes={0})
        without_component = decode_clip(data,("Light",),{("Light",): 0},None)
        colored, = Scene((node,),(with_component,)).layers()
        unchanged_tint, = Scene((node,),(without_component,)).layers()
        self.assertEqual((colored.tint,colored.alpha),((153,255,255),.2))
        self.assertEqual((unchanged_tint.tint,unchanged_tint.alpha),((0,255,255),.5))
        self.assertTrue(colored.additive)


class HealthGaugeTest(unittest.TestCase):
    def test_nearby_changes_retarget_the_visible_fill_and_keep_playing_feedback(self):
        curve = (key(0,0),key(1,1,incoming=2,outgoing=2))
        gauge = HealthGauge(300,0,1,curve,0,1,(8,-152),{HP_DAMAGE:.5,HP_RECOVER:.5})
        state,events = defaultdict(dict),{}
        fill = gauge.apply(state,events,1.03,((1,.8),(1.015,.6)))
        self.assertAlmostEqual(fill,.8625)
        self.assertEqual(state[0]["position"]["x"],8)
        self.assertAlmostEqual(state[0]["position"]["y"],-152+300*.8625)
        self.assertFalse(state[1]["m_IsActive"])
        self.assertAlmostEqual(events[HP_DAMAGE],.03)
        self.assertNotIn(HP_FULL,events)
        events.clear()
        fill = gauge.apply(state,events,1.2,((1,.8),(1.015,.6),(1.1,1)))
        self.assertEqual(fill,1)
        self.assertAlmostEqual(events[HP_RECOVER],.1)
        self.assertAlmostEqual(events[HP_FULL],.07,places=5)
        self.assertAlmostEqual(events[HP_DAMAGE],.2)

    def test_same_time_judgements_emit_one_health_change(self):
        changes = []
        record_health(changes,1,"break")
        record_health(changes,1,"max100")
        record_health(changes,2,"max1")
        self.assertEqual(changes,[(1,1-DEMO_BREAK_DAMAGE+DEMO_MAX_RECOVERY)])


class SharedButtonTest(unittest.TestCase):
    def setUp(self):
        self.button = SharedButton((3,4),60,(
            ButtonClip(((0,False),),0,False),
            ButtonClip(((0,False),(1,True),(10,True)),10,True),
            ButtonClip(((0,True),(20,False)),20,False),
        ))

    def test_same_frame_edges_follow_the_serialized_track_order(self):
        low_to_high = ((3,1,1.1),(4,1.1,1.5))
        high_to_low = ((4,1,1.1),(3,1.1,1.5))
        self.assertEqual(self.button.pose(66/60,low_to_high),(False,66))
        self.assertEqual(self.button.pose(66/60,high_to_low),(True,62))
        for intervals in (low_to_high,high_to_low):
            self.assertFalse(self.button.pose(67/60,intervals)[0])
            self.assertEqual(self.button.pose(68/60,intervals),(True,68))

    def test_release_between_intro_and_loop_activates_its_own_attack(self):
        tap = ((3,1,1),)
        self.assertEqual(self.button.pose(60/60,tap),(False,0))
        self.assertEqual(self.button.pose(61/60,tap),(True,61))
        self.assertEqual(self.button.pose(81/60,tap),(False,81))


class DemoTest(unittest.TestCase):
    def test_demo_finishes_with_its_selected_outcome_across_all_button_modes(self):
        for tracks in TRACKS.values():
            for profile,expected in (("mixed",None),("maxcombo","maxcombo"),("perfect","perfect")):
                with self.subTest(buttons=len(tracks),profile=profile):
                    chart = cues(tracks,SIDE_TRACKS,profile)
                    frame = frame_at(chart,60,auto_fever=True,clock=DEMO_CLOCK)
                    self.assertEqual(frame.clear_event,expected)
                    self.assertGreater(frame.best_combo,0)
                    self.assertEqual(bool(frame.breaks),profile=="mixed")
                    self.assertEqual(frame.rate==100,profile=="perfect")
                    self.assertEqual(frame_at(chart,90,auto_fever=True,clock=DEMO_CLOCK).score,frame.score)

    def test_side_miss_can_preserve_full_combo_but_prevents_perfect_play(self):
        chart = (Cue(3,.5,.63,"max"),Cue(SIDE_TRACKS[0],1,1.2,"max",missed_at=1.1))
        frame = frame_at(chart,2)
        self.assertEqual((frame.breaks,frame.best_combo,frame.rate,frame.clear_event),(0,2,50.5,"maxcombo"))

    def test_pause_continue_penalty_only_changes_final_score(self):
        frame = frame_at((Cue(3,.5,.63,"max"),),2)
        self.assertEqual((frame.score,frame.final_score(True),frame.final_score(False)),(1_000_000,990_000,1_000_000))
        self.assertEqual((frame.rate,frame.clear_event),(100,"perfect"))

    def test_result_ring_uses_judgement_counts_and_score_rolls_after_rate(self):
        chart = (Cue(3,.5,.63,"max"),Cue(4,1,1.13,"max80"),Cue(5,2,2.13,"break"))
        frame = frame_at(chart,3)
        self.assertEqual(frame.scoring_counts,(1,1,1))
        self.assertEqual(frame.result_reveal(0,False),(0,0,0,0))
        disc,ring,rate,score = frame.result_reveal(2.1,False)
        self.assertEqual((disc,ring,score),(1,1,0))
        self.assertTrue(0<rate<frame.rate)
        self.assertEqual(frame.result_reveal(4,True),(1,1,60,590000))

    def test_respect_v_clear_grade_uses_rate_independent_of_score_penalties(self):
        frame = frame_at((Cue(3,.5,.63,"max"),),2)
        for rate,grade in ((100,"S"),(97,"S"),(96.99,"A"),(90,"A"),(89.99,"B"),(80,"B"),(79.99,"C"),(0,"C")):
            with self.subTest(rate=rate):
                self.assertEqual(replace(frame,rate=rate,score=0,breaks=3).grade,grade)

    def test_score_and_rate_reproduce_the_opening_glory_day_capture(self):
        grades = ("max","max80","max","max","max90","max")
        opening = tuple(Cue(3,i,i+.13,grade) for i,grade in enumerate(grades,1))
        chart = opening+tuple(Cue(3,10+i,10.13+i,"max") for i in range(828-len(opening)))
        frames = [frame_at(chart,i) for i in range(1,7)]
        self.assertEqual([frame.score for frame in frames],[1207,2173,3381,4589,5676,6884])
        self.assertEqual([frame.rate for frame in frames[:4]],[100,90,100-20/3,95])

    def test_long_note_combo_ticks_do_not_increase_score_or_rate(self):
        chart = (Cue(3,1,2,"max80",True),Cue(4,3,3.13,"max"))
        head,held,tail = (frame_at(chart,t,auto_fever=True) for t in (1.01,1.65,2))
        self.assertGreater(held.combo[0],head.combo[0])
        self.assertEqual((head.score,held.score,tail.score),(266666,266666,533333))
        self.assertEqual((head.rate,held.rate,tail.rate),(80,80,80))

    def test_late_key_lights_after_missed_hold_without_recapturing_the_tail(self):
        missed = Cue(3,1,2,"max",True,missed_at=1.09,late_key=(1.17,1.35))
        self.assertNotIn(3,frame_at((missed,),1.1).keys)
        frame = frame_at((missed,),1.2)
        self.assertEqual(frame.keys[3][0],"press")
        self.assertEqual(frame.judgement[0],"break")
        self.assertNotIn(3,frame.hits)
        self.assertEqual(frame.combo[0],0)
        self.assertEqual(frame_at((missed,),1.4).keys[3][0],"release")
        self.assertIsNone(missed.held_age(1.2))
        self.assertLess(missed.position(1.2)[0],0)

    def test_missed_side_reports_max1_without_releasing_fever_or_playing_a_hit(self):
        notes = tuple(Cue(3,i,i+.13,"max") for i in range(1,FEVER_FULL_TAPS+1))
        good_side = Cue(9,46.2,46.65,"max",True)
        side = Cue(9,47,48,"max",True,missed_at=47.06)
        sequence = (*notes,good_side,side)
        before = frame_at(sequence,47.04,auto_fever=True)
        failed = frame_at(sequence,47.07,auto_fever=True)
        self.assertEqual(failed.judgement[0],"max1")
        self.assertEqual(failed.combo[0],before.combo[0]+2)
        self.assertEqual(failed.fever.level,2)
        self.assertEqual(failed.fever.progress,before.fever.progress)
        self.assertNotIn(9,failed.keys)
        self.assertNotIn(9,failed.hits)
        self.assertIsNone(side.held_age(47.5))
        self.assertLess(side.position(47.5)[0],0)
        self.assertIsNone(timing_inputs(sequence,47.07)[-1].offset)

    def test_timing_uses_inputs_and_tail_judgements_without_counting_hold_ticks(self):
        cue = Cue(3,1,2,"max80",True,timing_offset=-2.5)
        samples = timing_inputs((cue,),2)
        self.assertEqual(samples,[TimingInput(1,80,-2.5),TimingInput(2,80,None)])

    def test_fever_triggering_max_counts_at_the_previous_multiplier(self):
        sequence = tuple(Cue(3,step,step+.13,"max") for step in range(1,FEVER_FULL_TAPS+2))
        before = frame_at(sequence,FEVER_FULL_TAPS-1,auto_fever=True)
        first = frame_at(sequence,FEVER_FULL_TAPS,auto_fever=True)
        after = frame_at(sequence,FEVER_FULL_TAPS+1,auto_fever=True)
        self.assertEqual(before.fever.level,0)
        self.assertAlmostEqual(before.fever.progress,45/46)
        self.assertEqual(first.fever.level,2)
        self.assertEqual(first.combo[0],46)
        self.assertEqual(after.combo[0],48)

    def test_fever_hold_ticks_charge_half_except_the_tail(self):
        sequence = (Cue(3,1,1.36,"max",True),)
        before = frame_at(sequence,1.35,auto_fever=True)
        released = frame_at(sequence,1.36,auto_fever=True)
        self.assertEqual((before.combo[0],released.combo[0]),(4,5))
        self.assertAlmostEqual(before.fever.progress,4/92)
        self.assertAlmostEqual(released.fever.progress,6/92)

    def test_fever_activates_after_all_notes_in_the_triggering_chord(self):
        sequence = tuple(Cue(3,step,step+.13,"max") for step in range(1,FEVER_FULL_TAPS))
        sequence += tuple(Cue(track,46,46.13,"max") for track in (3,4))
        sequence += (Cue(5,47,47.13,"max"),)
        frame = frame_at(sequence,46,auto_fever=True)
        self.assertEqual(frame.fever.level,2)
        self.assertEqual(frame.combo[0],47)
        self.assertEqual(frame.fever.progress,0)
        after = frame_at(sequence,47,auto_fever=True)
        self.assertEqual(after.combo[0],49)
        self.assertAlmostEqual(after.fever.progress,1/46)

    def test_fever_renewal_replays_the_pulse_and_keeps_x5_combo(self):
        sequence = tuple(Cue(3,step,step+.13,"max") for step in range(1,FEVER_FULL_TAPS*6+2))
        renew = 5*FEVER_FULL_TAPS
        before = frame_at(sequence,renew-1,auto_fever=True)
        first = frame_at(sequence,renew,auto_fever=True)
        second = frame_at(sequence,renew+FEVER_FULL_TAPS,auto_fever=True)
        self.assertEqual((before.fever.level,first.fever.level,second.fever.level),(5,6,6))
        self.assertEqual((first.fever.age,second.fever.age),(0,0))
        self.assertEqual(first.combo[0]-before.combo[0],5)
        self.assertEqual(second.combo[0]-first.combo[0],5*FEVER_FULL_TAPS)

    def test_fever_persists_during_a_gap_and_ends_at_break(self):
        sequence = tuple(Cue(3,step,step+.13,"max") for step in range(1,FEVER_FULL_TAPS+1))
        sequence += (Cue(3,47,47.13,"max"),)
        sequence += (Cue(4,95,95.13,"break"),Cue(3,96,96.13,"max"))
        waiting = frame_at(sequence,94.8,auto_fever=True)
        broken = frame_at(sequence,95.1,auto_fever=True)
        restarted = frame_at(sequence,96,auto_fever=True)
        self.assertEqual(waiting.fever.level,2)
        self.assertEqual(broken.fever.level,0)
        self.assertAlmostEqual(broken.fever.age,.1)
        self.assertAlmostEqual(broken.fever.progress,1/46)
        self.assertEqual(restarted.combo[0],1)
        self.assertAlmostEqual(restarted.fever.progress,2/46)

    def test_break_during_first_charge_keeps_the_bar(self):
        sequence = (Cue(3,1,1.13,"max"),Cue(4,2,2.13,"break"))
        frame = frame_at(sequence,2,auto_fever=True)
        self.assertEqual(frame.fever.level,0)
        self.assertAlmostEqual(frame.fever.progress,1/46)
        self.assertEqual(frame.combo[0],0)

    def test_pause_ends_fever_after_the_hit_and_preserves_charge_and_combo(self):
        sequence = tuple(Cue(3,step,step+.13,"max") for step in range(1,FEVER_FULL_TAPS+4))
        last_hit = FEVER_FULL_TAPS+1
        active = frame_at(sequence,last_hit,auto_fever=True)
        paused = frame_at(sequence,last_hit,auto_fever=True,fever_stops=(last_hit,))
        self.assertEqual(active.fever.level,2)
        self.assertEqual((paused.fever.level,paused.fever.age,paused.fever.gear_age),(0,0,0))
        self.assertEqual(paused.fever.progress,active.fever.progress)
        self.assertEqual((paused.combo,paused.score,paused.breaks),(active.combo,active.score,active.breaks))
        resumed = frame_at(sequence,last_hit+1,auto_fever=True,fever_stops=(last_hit,last_hit+.5))
        self.assertEqual(resumed.combo[0],active.combo[0]+1)
        self.assertAlmostEqual(resumed.fever.progress,2/46)
        self.assertEqual(resumed.fever.age,1)

    def test_pause_ends_an_explicit_multiplier_and_allows_a_later_activation(self):
        sequence = tuple(Cue(3,when,when+.13,"max") for when in (1,2,3))
        changes = ((0,3),(2.5,2))
        paused = frame_at(sequence,1,changes,fever_stops=(1,))
        resumed = frame_at(sequence,2,changes,fever_stops=(1,))
        active = frame_at(sequence,3,changes,fever_stops=(1,))
        self.assertEqual((paused.combo[0],resumed.combo[0],active.combo[0]),(3,4,6))
        self.assertEqual((paused.fever.level,resumed.fever.level,active.fever.level),(0,0,2))

    def test_hold_moves_then_shrinks_from_the_end_while_pressed(self):
        cue = Cue(3,1,2,"max",True)
        speed = SCROLL_UNITS_PER_SECOND
        self.assertEqual(cue.position(.5),(.5*speed,speed))
        self.assertEqual(cue.position(1),(0,speed))
        self.assertEqual(cue.position(1.5),(0,.5*speed))
        self.assertIsNone(cue.position(2))

    def test_scroll_speed_keeps_both_chart_anchors_and_changes_drop_exit(self):
        cue = Cue(3,1,2,"max",True)
        dropped = Cue(3,1,2,"max",True,HoldEnding(1.4,1.4,"break"))
        for rate in (280,1680,2520):
            self.assertEqual(cue.position(.5,scroll_rate=rate),(.5*rate,rate))
            self.assertEqual(cue.position(1,scroll_rate=rate),(0,rate))
            self.assertEqual(cue.position(1.5,scroll_rate=rate),(0,.5*rate))
            self.assertIsNone(cue.position(2,scroll_rate=rate))
            head,span = dropped.position(1.75,scroll_rate=rate)
            self.assertEqual(head+span,.25*rate)
            exit_time = 2+80/rate
            self.assertIsNotNone(dropped.position(exit_time-.001,scroll_rate=rate,drop_exit=80))
            self.assertIsNone(dropped.position(exit_time+.001,scroll_rate=rate,drop_exit=80))

    def test_fixture_triggers_keys_and_combo_on_the_same_clock(self):
        sequence = cues((3,4,5,6))
        frame = frame_at(sequence,1.96)
        self.assertEqual(frame.keys[3][0],"release")
        self.assertEqual(frame.keys[4][0],"press")
        self.assertEqual(frame.keys[5][0],"press")
        self.assertEqual(frame.combo[0],7)
        self.assertEqual(frame_at(sequence,5.75).combo[0],0)
        self.assertEqual(frame_at(sequence,6.1).combo[0],1)

    def test_side_track_hold_has_its_own_warning_and_hit_feedback(self):
        sequence = cues((10,3,4,5,6,7,8,11),(2,9))
        self.assertGreater(side_warnings(sequence,6.2)[2],0)
        self.assertNotIn(9,side_warnings(sequence,6.2))
        playing = frame_at(sequence,7.75)
        self.assertIn(2,playing.hits)
        self.assertNotIn(2,playing.keys)
        self.assertEqual(playing.keys[11][0],"press")
        self.assertGreater(side_warnings(sequence,7.75)[9],0)

    def test_side_warning_uses_header_ticks_across_a_tempo_change(self):
        cue = Cue(SIDE_TRACKS[0],7.42,8.18,"max",True)
        before = side_warnings((cue,),6.16,DEMO_CLOCK)
        after = side_warnings((cue,),6.17,DEMO_CLOCK)
        self.assertEqual(before,{})
        self.assertAlmostEqual(after[cue.track],6.17-DEMO_CLOCK.time_at(696))
        self.assertAlmostEqual(DEMO_CLOCK.tick_at(cue.start)-696,144.32)

    def test_hold_cues_keep_counting_during_the_hold_and_once_at_release(self):
        sequence = (Cue(3,1,1.5,"max80",True),)
        self.assertEqual(frame_at(sequence,1.08).combo[0],1)
        self.assertEqual(frame_at(sequence,1.1045).combo[0],2)
        self.assertEqual(frame_at(sequence,1.33).combo[0],4)
        released = frame_at(sequence,1.5)
        self.assertEqual(released.hits[3],("max80",0))
        self.assertEqual(released.keys[3],("release",0))
        self.assertEqual(released.combo,(6,0,.5))

    def test_early_release_stops_ticks_and_does_not_judge_the_tail_twice(self):
        cue = Cue(3,1,2,"max",True,HoldEnding(1.4,1.4,"break"))
        self.assertEqual(frame_at((cue,),1.39).combo[0],4)
        broken = frame_at((cue,),1.4)
        self.assertEqual(broken.judgement,("break",0))
        self.assertEqual(broken.keys[3],("release",0))
        self.assertEqual(broken.combo[0],0)
        self.assertNotIn(3,broken.hits)
        self.assertIsNone(cue.held_age(1.4))
        head_before,span_before = cue.position(1.3999)
        head_at,span_at = cue.position(1.4)
        self.assertEqual(head_before,0)
        self.assertLess(abs(head_at),SCROLL_UNITS_PER_SECOND/96)
        self.assertLess(abs(span_at-span_before),SCROLL_UNITS_PER_SECOND/96)
        head,span = cue.position(1.6)
        self.assertAlmostEqual(head+span,.4*SCROLL_UNITS_PER_SECOND)
        self.assertLess(head,0)
        self.assertIsNotNone(cue.position(2.03,drop_exit=76))
        self.assertIsNone(cue.position(2.06,drop_exit=76))
        expired = frame_at((cue,),2.1)
        self.assertEqual(expired.combo[0],0)
        self.assertEqual(expired.judgement[0],"break")

    def test_accepted_early_release_retires_the_tail_before_the_chart_end(self):
        cue = Cue(3,1,2,"max",True,HoldEnding(1.96,1.96,"max"))
        self.assertIsNotNone(cue.position(1.959))
        self.assertIsNone(cue.position(1.96))
        self.assertIsNone(cue.position(2.01,drop_exit=76))
        self.assertFalse(cue.dropped(1.96))
        result = frame_at((cue,),1.96)
        self.assertEqual(result.keys[3],("release",0))
        self.assertEqual(result.score,1_000_000)
        self.assertEqual(timing_inputs((cue,),1.96),[TimingInput(1,100,0),TimingInput(1.96,100,None)])

    def test_overheld_note_leaves_the_lane_and_keeps_the_key_down_until_release(self):
        cue = Cue(4,1,1.5,"max",True,HoldEnding(1.9,1.72,"max1"))
        sequence = (cue,)
        ending = frame_at(sequence,1.65,auto_fever=True)
        self.assertIsNone(cue.position(1.65))
        self.assertEqual(ending.keys[4][0],"press")
        penalized = frame_at(sequence,1.72,auto_fever=True)
        self.assertEqual(penalized.judgement,("max1",0))
        self.assertEqual(penalized.keys[4][0],"press")
        self.assertEqual(penalized.combo[0],ending.combo[0]+1)
        self.assertEqual(penalized.fever.progress,ending.fever.progress)
        self.assertNotIn(4,penalized.hits)
        late_release = replace(cue,ending=HoldEnding(1.72,1.72,"max1"))
        released = frame_at((late_release,),1.72)
        self.assertEqual(released.keys[4],("release",0))
        self.assertEqual(released.judgement,("max1",0))
        self.assertNotIn(4,released.hits)
        self.assertEqual(frame_at(sequence,1.9).keys[4],("release",0))

    def test_fever_applies_only_to_events_after_each_level_change(self):
        sequence = (Cue(3,1,1.5,"max",True),)
        changes = [(11.2,2),(11.4,6)]
        self.assertEqual(frame_at(sequence,1.33,changes,10).combo[0],6)
        self.assertEqual(frame_at(sequence,1.51,changes,10).combo[0],16)
        self.assertEqual(frame_at(sequence,1.51,changes,20).combo[0],30)

    def test_holds_on_two_tracks_each_count_and_share_the_title_lifetime(self):
        sequence = (Cue(3,1,1.42,"max",True),Cue(4,1,1.42,"max",True))
        active = frame_at(sequence,1.22,[(0,3)])
        self.assertEqual(active.combo[0],18)
        self.assertAlmostEqual(active.combo[1],.22-20/96)
        self.assertAlmostEqual(active.combo[2],.22)
        released = frame_at(sequence,1.42)
        self.assertEqual(released.combo[0],12)

    def test_speedup_updates_the_pending_count_from_the_last_tick(self):
        clock = ChartClock(((0,120),(1.5,180)))
        cue = Cue(3,1,2,"max",True)
        self.assertEqual((clock.tick_at(1),clock.tick_at(1.5),clock.tick_at(2)),(96,144,216))
        self.assertEqual([frame_at((cue,),time,clock=clock).combo[0]
                          for time in (1.49,1.51,1.56,1.99,2)],[5,5,6,8,9])
        for time,remaining in ((1.25,96),(1.5,72),(1.75,36)):
            self.assertEqual(cue.position(time,scroll_rate=96,clock=clock),(0,remaining))

    def test_slowdown_flushes_pending_combo_ticks_after_a_single_tail_score(self):
        clock = ChartClock(((0,180),(1.5,120)))
        notes = (Cue(3,1,2,"max80",True),Cue(4,1,2,"max80",True))
        flush_at = clock.time_at(265)
        before,tail,after = (frame_at(notes,time,clock=clock) for time in (1.99,2,flush_at))
        self.assertEqual((before.combo[0],tail.combo[0],after.combo[0]),(20,22,28))
        self.assertEqual((before.score,tail.score,after.score),(400000,800000,800000))
        self.assertEqual(after.combo[1],0)
        self.assertEqual([(time,weight) for time,_,weight in notes[0].hit_samples(clock) if time>=2],
                         [(2,2),(flush_at,1),(flush_at,1),(flush_at,1)])
        dropped = replace(notes[0],ending=HoldEnding(1.5,1.5,"break"))
        self.assertEqual([result for time,result,_ in dropped.hit_samples(clock) if time==1.5],["break"])

    def test_title_starts_over_after_an_idle_gap_with_combo_intact(self):
        sequence = (Cue(3,1,1.1,"max"),Cue(4,2.1,2.2,"max"))
        active = frame_at(sequence,2.16,combo_duration=1)
        self.assertEqual(active.combo[0],2)
        self.assertAlmostEqual(active.combo[1],active.combo[2])

class TimingIndicatorTest(unittest.TestCase):
    def test_narrowing_and_widening_follow_consecutive_judgements(self):
        tiers = (TimingTier(160,10,40,15,0),TimingTier(150,6,70,25,3),TimingTier(140,3,100,0,3))
        good = tuple(TimingInput(index/10,100,0) for index in range(40))
        before = timing_scale(tiers,good,1.39,.25)
        turning = timing_scale(tiers,good,1.5,.25)
        narrow = timing_scale(tiers,good,4.25,.25)
        self.assertEqual(before.tier,0)
        self.assertEqual(turning.tier,1)
        self.assertGreater(turning.width,150)
        self.assertEqual(narrow.tier,2)
        self.assertAlmostEqual(narrow.spacing,140/3)
        weak = tuple(TimingInput(5+index/10,40,-6.5) for index in range(6))
        self.assertEqual(timing_scale(tiers,good+weak,5.41,.25).tier,1)
        self.assertEqual(timing_scale(tiers,good+weak,6,.25).tier,0)
