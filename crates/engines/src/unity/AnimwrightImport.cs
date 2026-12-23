using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using UnityEditor;
using UnityEditor.Animations;
using UnityEngine;
using Object = UnityEngine.Object;

/// <summary>
/// Builds clips, an Animator Controller and a prefab from what Animwright exported. It runs by itself
/// after an export, and from Tools > Animwright > Import Again. Assets keep their identity, so what
/// uses them keeps working, and states that were added to a controller by hand stay.
/// </summary>
public class AnimwrightImport : AssetPostprocessor
{
    const string Package = "com.unity.cloud.gltfast";
    const string Manifest = "animwright.json";
    const string Result = "imported.json";
    const string SpriteManifest = "animwright_sprites.json";
    const string SpriteResult = "imported_sprites.json";
    const string Receiver = "OnAnimwrightEvent";
    // Centimetres. Rounding stays far below this.
    const float Tolerance = 0.5f;

    static bool waiting;

#pragma warning disable 0649
    // Named after the fields of the files.
    [Serializable]
    class Character
    {
        public long id;
        public string engine;
        public string character;
        public string model;
        public string root;
        public Clip[] clips;
    }

    [Serializable]
    class Clip
    {
        public string name;
        public float fps;
        public int frames;
        public bool loop;
        public bool root_motion;
        public Event[] events;
    }

    [Serializable]
    class Event
    {
        public string name;
        public float time;
    }

    [Serializable]
    class SpriteSettings
    {
        public long id;
        public string name;
        public string[] sheets;
    }
#pragma warning restore 0649

    [Serializable]
    class Report
    {
        public long id;
        public string engine;
        public List<ClipReport> clips = new List<ClipReport>();
        public List<string> problems = new List<string>();
    }

    [Serializable]
    class ClipReport
    {
        public string name;
        public string asset;
        public float off_by;
        public string off_where;
        public List<string> events = new List<string>();
        public List<string> problems = new List<string>();
    }

    [InitializeOnLoadMethod]
    static void OnLoad()
    {
        // The files may have arrived together with this script.
        Later();
    }

    static void OnPostprocessAllAssets(string[] imported, string[] deleted, string[] moved, string[] movedFrom)
    {
        if (imported.Any(p => Path.GetFileName(p) == Manifest || Path.GetFileName(p) == SpriteManifest || p.EndsWith(".glb")))
            Later();
    }

    static void Later()
    {
        if (waiting)
            return;
        waiting = true;
        EditorApplication.delayCall += () =>
        {
            waiting = false;
            Run(false);
        };
    }

    [MenuItem("Tools/Animwright/Import Again")]
    public static void All()
    {
        Run(true);
    }

    static void Run(bool again)
    {
        foreach (var path in Find(Manifest))
        {
            var folder = Folder(path);
            var about = JsonUtility.FromJson<Character>(File.ReadAllText(path));
            if (about.engine != "unity" || !again && IsDone(folder + "/" + Result, about.id))
                continue;
            var model = AssetDatabase.LoadAssetAtPath<GameObject>(folder + "/" + about.model);
            if (model == null)
            {
                AskForPackage(folder + "/" + about.model);
                continue;
            }
            ImportCharacter(folder, about, model, Json.Read(File.ReadAllText(path)));
        }
        foreach (var path in Find(SpriteManifest))
        {
            var folder = Folder(path);
            var about = JsonUtility.FromJson<SpriteSettings>(File.ReadAllText(path));
            // Unreal's settings have the same file name, but no name for a prefab.
            if (!string.IsNullOrEmpty(about.name) && (again || !IsDone(folder + "/" + SpriteResult, about.id)))
                ImportSprites(folder, about);
        }
    }

    static IEnumerable<string> Find(string file)
    {
        return AssetDatabase.FindAssets(Path.GetFileNameWithoutExtension(file) + " t:TextAsset", new[] { "Assets" })
            .Select(AssetDatabase.GUIDToAssetPath).Where(p => Path.GetFileName(p) == file).Distinct().ToList();
    }

    static string Folder(string path)
    {
        return path.Substring(0, path.LastIndexOf('/'));
    }

    static bool IsDone(string result, long id)
    {
        return File.Exists(result) && JsonUtility.FromJson<Report>(File.ReadAllText(result)).id == id;
    }

    static void AskForPackage(string model)
    {
        if (UnityEditor.PackageManager.PackageInfo.FindForAssetPath("Packages/" + Package) != null)
        {
            Debug.LogError("Animwright: Unity could not import " + model);
            return;
        }
        const string question = "Animwright's characters are GLB files. Unity reads them with its own package " + Package + ".";
        if (Application.isBatchMode)
            Debug.LogError("Animwright: " + question + " Add it to the project first.");
        else if (!SessionState.GetBool("AnimwrightAsked", false))
        {
            SessionState.SetBool("AnimwrightAsked", true);
            if (EditorUtility.DisplayDialog("Animwright", question, "Add the package", "Not now"))
                UnityEditor.PackageManager.Client.Add(Package);
        }
    }

    static void ImportCharacter(string folder, Character about, GameObject model, Dictionary<string, object> places)
    {
        var report = new Report { id = about.id, engine = "Unity " + Application.unityVersion };
        try
        {
            var sources = AssetDatabase.LoadAllAssetsAtPath(folder + "/" + about.model).OfType<AnimationClip>().ToList();
            var made = new List<KeyValuePair<Clip, AnimationClip>>();
            foreach (var clip in about.clips)
            {
                var note = new ClipReport { name = clip.name };
                report.clips.Add(note);
                try
                {
                    var source = sources.FirstOrDefault(s => s.name == clip.name);
                    if (source == null)
                        throw new Exception("the GLB has no such clip in Unity");
                    // Before the root's travel is moved, because it is measured on the joints.
                    Measure(model, source, clip, places, note);
                    note.asset = folder + "/" + clip.name + ".anim";
                    var own = MakeClip(source, clip, model, about.root, note.asset);
                    foreach (var e in AnimationUtility.GetAnimationEvents(own))
                        note.events.Add(e.stringParameter + " at frame " + Mathf.RoundToInt(e.time * clip.fps));
                    if (note.events.Count != clip.events.Length)
                        note.problems.Add("some events were lost");
                    made.Add(new KeyValuePair<Clip, AnimationClip>(clip, own));
                }
                catch (Exception error)
                {
                    note.problems.Add(error.Message);
                }
            }
            var controller = MakeController(folder + "/" + about.character + ".controller", made.Select(m => m.Value));
            MakePrefab(folder + "/" + about.character + ".prefab", model, controller, made.Any(m => m.Key.root_motion));
        }
        catch (Exception error)
        {
            Debug.LogException(error);
            report.problems.Add(error.Message);
        }
        Finish(report, folder + "/" + Result);
    }

    static void Finish(Report report, string path)
    {
        foreach (var clip in report.clips)
            foreach (var problem in clip.problems)
                Debug.LogError("Animwright: " + clip.name + ": " + problem);
        foreach (var problem in report.problems)
            Debug.LogError("Animwright: " + problem);
        File.WriteAllText(path, JsonUtility.ToJson(report, true));
        AssetDatabase.SaveAssets();
        AssetDatabase.ImportAsset(path);
    }

    static AnimationClip MakeClip(AnimationClip source, Clip about, GameObject model, string root, string path)
    {
        var clip = Object.Instantiate(source);
        clip.name = about.name;
        clip.legacy = false;
        clip.wrapMode = WrapMode.Default;
        if (about.root_motion)
            MoveTravel(clip, model, root);
        SetLoop(clip, about.loop);
        SetEvents(clip, about.events);
        return Keep(clip, path);
    }

    static void SetLoop(AnimationClip clip, bool loop)
    {
        var settings = AnimationUtility.GetAnimationClipSettings(clip);
        settings.loopTime = loop;
        AnimationUtility.SetAnimationClipSettings(clip, settings);
    }

    static void SetEvents(AnimationClip clip, IEnumerable<Event> events)
    {
        AnimationUtility.SetAnimationEvents(clip, events.Select(e => new AnimationEvent
        {
            functionName = Receiver,
            stringParameter = e.name,
            time = e.time,
            messageOptions = SendMessageOptions.DontRequireReceiver,
        }).ToArray());
    }

    /// <summary>Writes over the asset that is there, so that what uses it keeps working.</summary>
    static T Keep<T>(T made, string path) where T : Object
    {
        var old = AssetDatabase.LoadAssetAtPath<T>(path);
        if (old == null)
        {
            AssetDatabase.CreateAsset(made, path);
            return made;
        }
        EditorUtility.CopySerialized(made, old);
        old.name = Path.GetFileNameWithoutExtension(path);
        EditorUtility.SetDirty(old);
        Object.DestroyImmediate(made);
        return old;
    }

    /// <summary>
    /// An Animator without an avatar takes the movement of its own object as root motion, so the
    /// travel goes from the root joint to there.
    /// </summary>
    static void MoveTravel(AnimationClip clip, GameObject model, string root)
    {
        var joint = model.GetComponentsInChildren<Transform>(true).FirstOrDefault(t => t.name == root);
        if (joint == null || joint == model.transform)
            throw new Exception("the model has no root joint " + root);
        var path = AnimationUtility.CalculateTransformPath(joint, model.transform);
        var bindings = "xyz".Select(axis => EditorCurveBinding.FloatCurve(path, typeof(Transform), "m_LocalPosition." + axis)).ToArray();
        var curves = bindings.Select(b => AnimationUtility.GetEditorCurve(clip, b)).ToArray();
        if (curves.Any(c => c == null || c.length == 0))
            throw new Exception("the root joint does not move in Unity");
        Func<float, Vector3> at = time => new Vector3(curves[0].Evaluate(time), curves[1].Evaluate(time), curves[2].Evaluate(time));
        var start = at(0f);
        var travel = new[] { new AnimationCurve(), new AnimationCurve(), new AnimationCurve() };
        foreach (var time in curves.SelectMany(c => c.keys).Select(k => k.time).Distinct().OrderBy(t => t))
        {
            var gone = model.transform.InverseTransformVector(joint.parent.TransformVector(at(time) - start));
            for (var i = 0; i < 3; i++)
                travel[i].AddKey(new Keyframe(time, gone[i]));
        }
        for (var i = 0; i < 3; i++)
        {
            for (var k = 0; k < travel[i].length; k++)
            {
                AnimationUtility.SetKeyLeftTangentMode(travel[i], k, AnimationUtility.TangentMode.Linear);
                AnimationUtility.SetKeyRightTangentMode(travel[i], k, AnimationUtility.TangentMode.Linear);
            }
            AnimationUtility.SetEditorCurve(clip, bindings[i], AnimationCurve.Constant(0f, clip.length, start[i]));
            AnimationUtility.SetEditorCurve(clip, EditorCurveBinding.FloatCurve("", typeof(Transform), "m_LocalPosition." + "xyz"[i]), travel[i]);
        }
    }

    static AnimatorController MakeController(string path, IEnumerable<AnimationClip> clips)
    {
        var controller = AssetDatabase.LoadAssetAtPath<AnimatorController>(path);
        if (controller == null)
            controller = AnimatorController.CreateAnimatorControllerAtPath(path);
        var machine = controller.layers[0].stateMachine;
        foreach (var clip in clips)
        {
            var state = machine.states.Select(s => s.state).FirstOrDefault(s => s.name == clip.name);
            if (state == null)
            {
                state = machine.AddState(clip.name);
                state.motion = clip;
                // A clip that repeats is a better start than a strike.
                if (clip.isLooping && !IsLoop(machine.defaultState))
                    machine.defaultState = state;
            }
            else if (state.motion == null)
                state.motion = clip;
        }
        EditorUtility.SetDirty(controller);
        return controller;
    }

    static bool IsLoop(AnimatorState state)
    {
        return state != null && state.motion != null && state.motion.isLooping;
    }

    static void MakePrefab(string path, GameObject model, AnimatorController controller, bool travels)
    {
        // The person may have changed it since. It follows the model by itself.
        if (AssetDatabase.LoadAssetAtPath<GameObject>(path) != null)
            return;
        var made = (GameObject)PrefabUtility.InstantiatePrefab(model);
        try
        {
            foreach (var old in made.GetComponentsInChildren<Animation>(true))
                Object.DestroyImmediate(old);
            var animator = made.GetComponent<Animator>();
            if (animator == null)
                animator = made.AddComponent<Animator>();
            animator.runtimeAnimatorController = controller;
            animator.applyRootMotion = travels;
            made.AddComponent<AnimwrightEvents>();
            PrefabUtility.SaveAsPrefabAsset(made, path);
        }
        finally
        {
            Object.DestroyImmediate(made);
        }
    }

    /// <summary>Compares where Unity puts the joints with where Animwright had them.</summary>
    static void Measure(GameObject model, AnimationClip source, Clip about, Dictionary<string, object> places, ClipReport note)
    {
        var wanted = about.frames / about.fps;
        if (Mathf.Abs(source.length - wanted) > 0.001f)
            note.problems.Add("it lasts " + source.length + " s, not " + wanted + " s");
        var clip = ((List<object>)places["clips"]).Cast<Dictionary<string, object>>().First(c => (string)c["name"] == about.name);
        var shown = Object.Instantiate(model);
        shown.hideFlags = HideFlags.HideAndDontSave;
        shown.transform.SetPositionAndRotation(Vector3.zero, Quaternion.identity);
        try
        {
            var joints = new Dictionary<string, Transform>();
            foreach (var joint in shown.GetComponentsInChildren<Transform>(true))
                joints[joint.name] = joint;
            note.off_by = -1f;
            foreach (Dictionary<string, object> sample in (List<object>)clip["joints"])
            {
                var frame = (double)sample["frame"];
                source.SampleAnimation(shown, Mathf.Min((float)frame / about.fps, source.length));
                foreach (var pair in (Dictionary<string, object>)sample["at"])
                {
                    if (!joints.TryGetValue(pair.Key, out var joint))
                    {
                        note.problems.Add("the model has no joint " + pair.Key);
                        continue;
                    }
                    var at = ((List<object>)pair.Value).Select(n => (float)(double)n).ToArray();
                    // glTF's X points the other way in Unity.
                    var off = 100f * Vector3.Distance(joint.position, new Vector3(-at[0], at[1], at[2]));
                    if (off > note.off_by)
                    {
                        note.off_by = off;
                        note.off_where = pair.Key + ", frame " + frame;
                    }
                }
            }
        }
        finally
        {
            Object.DestroyImmediate(shown);
        }
        if (note.off_by > Tolerance)
            note.problems.Add("the pose differs from Animwright's");
    }

    static void ImportSprites(string folder, SpriteSettings about)
    {
        var report = new Report { id = about.id, engine = "Unity " + Application.unityVersion };
        try
        {
            var clips = new List<AnimationClip>();
            Sprite first = null;
            foreach (var sheet in about.sheets)
            {
                var data = Json.Read(File.ReadAllText(folder + "/" + sheet + ".json"));
                var cells = (Dictionary<string, object>)data["frames"];
                var sprites = MakeSprites(folder, sheet, data, cells);
                foreach (Dictionary<string, object> strip in (List<object>)data["animations"])
                {
                    var note = new ClipReport { name = (string)strip["name"] };
                    report.clips.Add(note);
                    note.asset = folder + "/" + note.name + ".anim";
                    var clip = MakeSpriteClip(strip, cells, sprites, note.asset);
                    foreach (var e in AnimationUtility.GetAnimationEvents(clip))
                        note.events.Add(e.stringParameter + " at " + e.time.ToString("0.000") + " s");
                    clips.Add(clip);
                    if (first == null || clip.isLooping && !clips[0].isLooping)
                        first = sprites[(string)((List<object>)strip["frames"])[0]];
                }
            }
            var controller = MakeController(folder + "/" + about.name + ".controller", clips);
            var path = folder + "/" + about.name + ".prefab";
            if (AssetDatabase.LoadAssetAtPath<GameObject>(path) == null)
            {
                var made = new GameObject(about.name, typeof(SpriteRenderer), typeof(Animator), typeof(AnimwrightEvents));
                made.GetComponent<SpriteRenderer>().sprite = first;
                made.GetComponent<Animator>().runtimeAnimatorController = controller;
                PrefabUtility.SaveAsPrefabAsset(made, path);
                Object.DestroyImmediate(made);
            }
        }
        catch (Exception error)
        {
            Debug.LogException(error);
            report.problems.Add(error.Message);
        }
        Finish(report, folder + "/" + SpriteResult);
    }

    static float Number(object of, params string[] path)
    {
        foreach (var key in path)
            of = ((Dictionary<string, object>)of)[key];
        return (float)(double)of;
    }

    static Dictionary<string, Sprite> MakeSprites(string folder, string sheet, Dictionary<string, object> data, Dictionary<string, object> cells)
    {
        var meta = (Dictionary<string, object>)data["meta"];
        var about = (Dictionary<string, object>)meta["animwright"];
        var image = folder + "/" + (string)meta["image"];
        var importer = (TextureImporter)AssetImporter.GetAtPath(image);
        importer.textureType = TextureImporterType.Sprite;
        importer.spriteImportMode = SpriteImportMode.Single;
        importer.filterMode = (bool)about["pixel"] ? FilterMode.Point : FilterMode.Bilinear;
        importer.textureCompression = TextureImporterCompression.Uncompressed;
        importer.mipmapEnabled = false;
        importer.npotScale = TextureImporterNPOTScale.None;
        importer.maxTextureSize = 8192;
        importer.SaveAndReimport();
        var texture = AssetDatabase.LoadAssetAtPath<Texture2D>(image);

        // A model unit is a metre. A character without a 3D size gets Unity's usual 100 pixels.
        var scale = about["pixels_per_unit"] is double pixels ? (float)pixels : 100f;
        var path = folder + "/" + sheet + "_sprites.asset";
        var old = AssetDatabase.LoadAllAssetsAtPath(path).OfType<Sprite>().ToDictionary(s => s.name);
        var created = old.Count > 0;
        var sprites = new Dictionary<string, Sprite>();
        foreach (var cell in cells)
        {
            var height = Number(cell.Value, "frame", "h");
            // Unity counts from the bottom.
            var rect = new Rect(Number(cell.Value, "frame", "x"), texture.height - Number(cell.Value, "frame", "y") - height, Number(cell.Value, "frame", "w"), height);
            var pivot = new Vector2(Number(cell.Value, "pivot", "x"), 1f - Number(cell.Value, "pivot", "y"));
            var sprite = Sprite.Create(texture, rect, pivot, scale, 0, SpriteMeshType.FullRect);
            sprite.name = cell.Key;
            if (old.TryGetValue(cell.Key, out var before))
            {
                EditorUtility.CopySerialized(sprite, before);
                EditorUtility.SetDirty(before);
                Object.DestroyImmediate(sprite);
                sprite = before;
            }
            else if (created)
                AssetDatabase.AddObjectToAsset(sprite, path);
            else
            {
                AssetDatabase.CreateAsset(sprite, path);
                sprite.name = cell.Key;
                created = true;
            }
            sprites[cell.Key] = sprite;
        }
        return sprites;
    }

    static AnimationClip MakeSpriteClip(Dictionary<string, object> strip, Dictionary<string, object> cells, Dictionary<string, Sprite> sprites, string path)
    {
        var frames = ((List<object>)strip["frames"]).Cast<string>().ToList();
        var starts = new List<float> { 0f };
        foreach (var frame in frames)
            starts.Add(starts.Last() + Number(cells[frame], "duration") / 1000f);
        // Unity shows the last key for one frame more, so a high rate keeps the length right.
        var clip = new AnimationClip { name = (string)strip["name"], frameRate = 1000f };
        var keys = frames.Select((f, i) => new ObjectReferenceKeyframe { time = starts[i], value = sprites[f] }).ToList();
        keys.Add(new ObjectReferenceKeyframe { time = starts.Last() - 0.001f, value = sprites[frames.Last()] });
        AnimationUtility.SetObjectReferenceCurve(clip, EditorCurveBinding.PPtrCurve("", typeof(SpriteRenderer), "m_Sprite"), keys.ToArray());

        var events = new List<Event>();
        if (strip["hit"] is double hit)
            events.Add(new Event { name = "Hit", time = starts[(int)hit] });
        foreach (var foot in (Dictionary<string, object>)strip["steps"])
        {
            var side = foot.Key.Substring(foot.Key.IndexOf('_') + 1).ToUpperInvariant();
            foreach (double at in (List<object>)foot.Value)
                events.Add(new Event { name = "Step_" + side, time = starts[(int)at] });
        }
        SetLoop(clip, (bool)strip["loop"]);
        SetEvents(clip, events.OrderBy(e => e.time));
        return Keep(clip, path);
    }

    /// <summary>JsonUtility reads no maps with free keys, such as joints and frames.</summary>
    class Json
    {
        readonly string text;
        int at;

        Json(string text)
        {
            this.text = text;
        }

        public static Dictionary<string, object> Read(string text)
        {
            return (Dictionary<string, object>)new Json(text).Value();
        }

        char Next()
        {
            while (char.IsWhiteSpace(text[at]) || text[at] == ',' || text[at] == ':')
                at++;
            return text[at];
        }

        object Value()
        {
            switch (Next())
            {
                case '{':
                    var map = new Dictionary<string, object>();
                    for (at++; Next() != '}';)
                    {
                        var key = Text();
                        map[key] = Value();
                    }
                    at++;
                    return map;
                case '[':
                    var list = new List<object>();
                    for (at++; Next() != ']';)
                        list.Add(Value());
                    at++;
                    return list;
                case '"':
                    return Text();
                case 't':
                    at += 4;
                    return true;
                case 'f':
                    at += 5;
                    return false;
                case 'n':
                    at += 4;
                    return null;
                default:
                    var start = at;
                    while (at < text.Length && "+-.0123456789eE".IndexOf(text[at]) >= 0)
                        at++;
                    return double.Parse(text.Substring(start, at - start), System.Globalization.CultureInfo.InvariantCulture);
            }
        }

        string Text()
        {
            Next();
            var made = new System.Text.StringBuilder();
            for (at++; text[at] != '"'; at++)
            {
                if (text[at] != '\\')
                {
                    made.Append(text[at]);
                    continue;
                }
                at++;
                switch (text[at])
                {
                    case 'n': made.Append('\n'); break;
                    case 't': made.Append('\t'); break;
                    case 'r': made.Append('\r'); break;
                    case 'b': made.Append('\b'); break;
                    case 'f': made.Append('\f'); break;
                    case 'u':
                        made.Append((char)Convert.ToInt32(text.Substring(at + 1, 4), 16));
                        at += 4;
                        break;
                    default: made.Append(text[at]); break;
                }
            }
            at++;
            return made.ToString();
        }
    }
}
