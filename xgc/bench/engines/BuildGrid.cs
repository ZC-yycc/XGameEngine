using UnityEditor;
using UnityEditor.Build;
using UnityEditor.Build.Reporting;
using UnityEditor.SceneManagement;
using UnityEngine;
using UnityEngine.Rendering;

public static class BuildGrid
{
    public static void Build()
    {
        PlayerSettings.productName = "GridBench";
        PlayerSettings.companyName = "XGC Bench";
        PlayerSettings.fullScreenMode = FullScreenMode.Windowed;
        PlayerSettings.defaultScreenWidth = 1280;
        PlayerSettings.defaultScreenHeight = 720;
        PlayerSettings.colorSpace = ColorSpace.Linear;
        PlayerSettings.SetScriptingBackend(NamedBuildTarget.Standalone, ScriptingImplementation.Mono2x);
        PlayerSettings.SetUseDefaultGraphicsAPIs(BuildTarget.StandaloneWindows64, false);
        PlayerSettings.SetGraphicsAPIs(BuildTarget.StandaloneWindows64, new[] { GraphicsDeviceType.Vulkan });
        var scene = EditorSceneManager.NewScene(NewSceneSetup.EmptyScene, NewSceneMode.Single);
        var bench = new GameObject("Grid").AddComponent<GridBench>();
        var box = GameObject.CreatePrimitive(PrimitiveType.Cube);
        bench.cube = box.GetComponent<MeshFilter>().sharedMesh;
        Object.DestroyImmediate(box);
        var mat = new Material(Shader.Find("Standard")) { enableInstancing = true, color = Color.white };
        mat.SetFloat("_Glossiness", .55f);
        AssetDatabase.CreateAsset(mat, "Assets/Grid.mat");
        bench.shared = mat;
        // 让构建器看到实例材质，保留对应的着色器变体。
        bench.gameObject.AddComponent<MeshRenderer>().sharedMaterial = mat;
        EditorSceneManager.SaveScene(scene, "Assets/Grid.unity");
        var report = BuildPipeline.BuildPlayer(new[] { "Assets/Grid.unity" }, "Player/Grid.exe",
            BuildTarget.StandaloneWindows64, BuildOptions.None);
        if (report.summary.result != BuildResult.Succeeded)
            throw new BuildFailedException(report.summary.result.ToString());
    }
}
