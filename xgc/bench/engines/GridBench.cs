using System;
using System.Collections;
using System.IO;
using System.Text;
using UnityEngine;
using UnityEngine.Rendering;
using Clock = System.Diagnostics.Stopwatch;

public sealed class GridBench : MonoBehaviour
{
    public Mesh cube;
    public Material shared;
    Camera eye;
    Transform[] objects;
    Vector3[] origins;
    Matrix4x4[] matrices;
    RenderParams draw;

    static long Micros(long ticks) => ticks * 1000000 / Clock.Frequency;

    void Place(int frame, int rows, bool moving)
    {
        float dx = (Math.Abs(frame % 60 - 30) - 15) * .002f * rows;
        eye.transform.position = new Vector3(dx, 0, -rows);
        if (matrices != null)
        {
            // 只有批量档使用显式实例，不创建独立游戏对象。
            for (int i = 0; i < matrices.Length; i += 511)
                Graphics.RenderMeshInstanced(draw, cube, 0, matrices, Math.Min(511, matrices.Length - i), i);
            return;
        }
        if (!moving) return;
        for (int i = 0; i < objects.Length; i++)
        {
            Vector3 p = origins[i];
            p.y += (Math.Abs((frame + i) % 24 - 12) - 6) * .02f;
            objects[i].position = p;
        }
    }

    IEnumerator Start()
    {
        string dir = Environment.GetEnvironmentVariable("GRID_DIR");
        Application.runInBackground = true;
        Application.targetFrameRate = -1;
        QualitySettings.vSyncCount = QualitySettings.antiAliasing = 0;
        QualitySettings.shadows = ShadowQuality.Disable;
        RenderSettings.ambientMode = AmbientMode.Flat;
        RenderSettings.ambientLight = new Color(.06f, .06f, .08f);
        RenderSettings.skybox = null;
        RenderSettings.reflectionIntensity = 0;
        var sun = new GameObject("Sun").AddComponent<Light>();
        sun.type = LightType.Directional;
        sun.transform.forward = new Vector3(.5f, -1, 1);
        sun.shadows = LightShadows.None;
        eye = new GameObject("Camera").AddComponent<Camera>();
        eye.clearFlags = CameraClearFlags.SolidColor;
        eye.backgroundColor = Color.black;
        eye.fieldOfView = 60;
        eye.nearClipPlane = .25f;
        eye.farClipPlane = 4000;
        eye.allowMSAA = eye.useOcclusionCulling = false;
        eye.renderingPath = RenderingPath.Forward;
        while (!SplashScreen.isFinished) yield return null;
        File.WriteAllText(Path.Combine(dir, "device.txt"),
            $"{Application.unityVersion} {SystemInfo.graphicsDeviceName} {SystemInfo.graphicsDeviceType} " +
            $"{Screen.width}x{Screen.height} vsync={QualitySettings.vSyncCount} instancing={shared.enableInstancing} " +
            $"triangles={cube.triangles.Length / 3}");
        foreach (string line in File.ReadAllLines(Path.Combine(dir, "plan.txt")))
        {
            var a = Array.ConvertAll(line.Split(' '), int.Parse);
            int n = a[0], cols = a[2], rows = a[3], warm = a[4], samples = a[5];
            string path = Path.Combine(dir, $"{n}-{a[1]}");
            long begin = Clock.GetTimestamp();
            bool batch = a[1] == 2;
            draw = new RenderParams(shared) { camera = eye, shadowCastingMode = ShadowCastingMode.Off };
            matrices = batch ? new Matrix4x4[n] : null;
            objects = new Transform[batch ? 0 : n];
            origins = new Vector3[objects.Length];
            for (int i = 0; i < n; i++)
            {
                var p = new Vector3(i % cols - (cols - 1) * .5f, i / cols - (rows - 1) * .5f, 0);
                if (batch)
                {
                    matrices[i] = Matrix4x4.TRS(p, Quaternion.identity, Vector3.one * .72f);
                    continue;
                }
                var go = new GameObject("Box", typeof(MeshFilter), typeof(MeshRenderer));
                go.GetComponent<MeshFilter>().sharedMesh = cube;
                var mesh = go.GetComponent<MeshRenderer>();
                mesh.sharedMaterial = shared;
                mesh.shadowCastingMode = ShadowCastingMode.Off;
                mesh.receiveShadows = false;
                objects[i] = go.transform;
                objects[i].localScale = Vector3.one * .72f;
                origins[i] = p;
                objects[i].position = origins[i];
            }
            long setup = Micros(Clock.GetTimestamp() - begin);
            long[] stamps = new long[samples + 1], updates = new long[samples];
            for (int f = 0; f < warm + samples; f++)
            {
                long start = Clock.GetTimestamp();
                Place(f, rows, a[1] == 1);
                if (f >= warm)
                {
                    stamps[f - warm] = start;
                    updates[f - warm] = Micros(Clock.GetTimestamp() - start);
                }
                yield return null;
            }
            stamps[samples] = Clock.GetTimestamp();
            // 在最后一个计时区间结束后固定到同一相位，回读本帧的真实窗口。
            Place(0, rows, a[1] == 1);
            yield return new WaitForEndOfFrame();
            var image = new Texture2D(Screen.width, Screen.height, TextureFormat.RGB24, false);
            image.ReadPixels(new Rect(0, 0, Screen.width, Screen.height), 0, 0);
            File.WriteAllBytes(path + ".png", image.EncodeToPNG());
            Destroy(image);
            for (int i = 0; i < objects.Length; i++)
                if (!objects[i].GetComponent<MeshRenderer>().isVisible)
                    throw new Exception($"Missing box {i}");
            var result = new StringBuilder($"{setup},-1\n");
            for (int i = 0; i < samples; i++)
                result.AppendLine($"{Micros(stamps[i+1] - stamps[i])},{updates[i]}");
            File.WriteAllText(path + ".csv", result.ToString());
            foreach (var t in objects) Destroy(t.gameObject);
            yield return null;
            yield return null;
        }
        Application.Quit();
    }
}
