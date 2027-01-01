"""NumPy 采集端的几何测试。常规证据回归无需 NumPy。"""
import unittest

import shadow_motion as motion

try:
    import numpy as np
except ImportError:
    np = None


@unittest.skipIf(np is None, "重算连续相机重投影需 NumPy")
class MotionTests(unittest.TestCase):
    def setUp(self):
        self.w = motion.WIDTH
        self.vis = np.arange(motion.PIXELS)
        self.identity = np.eye(4)
        # 正交投影，覆盖视口的薄平面和遮住右半边的近平面。
        self.boxes = np.array([[[0., 0., 0.8], [2., 2., 0.2]],
                               [[0.5, 0., 0.4], [1., 2., 0.2]]])

    def test_closest_face_and_pixel_center(self):
        faces, points = motion.geometry(np, self.identity, self.boxes, self.vis)
        left = self.vis % self.w < self.w//2
        np.testing.assert_allclose(points[left, 2], 0.7)
        np.testing.assert_allclose(points[~left, 2], 0.3)
        np.testing.assert_allclose(points[0, :2], [-1+1/self.w, 1-1/motion.HEIGHT])
        self.assertTrue((faces[left] == 5).all())
        self.assertTrue((faces[~left] == 11).all())

    def test_bilinear_history_skips_occlusion_and_offscreen_points(self):
        faces, points = motion.geometry(np, self.identity, self.boxes, self.vis)
        prev = self.identity.copy()
        prev[3, 0], prev[3, 1] = 1.5/self.w, -0.5/motion.HEIGHT
        parts, indices, weights = motion.reproject(np, points, self.vis, faces, (prev, faces))
        stable, edge, different, outside = parts
        np.testing.assert_array_equal(np.sort(np.concatenate(parts)), self.vis)
        self.assertIn(self.w//2-1, different)
        self.assertIn(self.w-1, outside)
        self.assertIn(motion.PIXELS-self.w, edge)
        self.assertEqual(stable[0], 0)
        np.testing.assert_array_equal(indices[0], [0, 1, self.w, self.w+1])
        np.testing.assert_allclose(weights[0], [0.1875, 0.5625, 0.0625, 0.1875])
        np.testing.assert_allclose(weights.sum(axis=1), 1)
        other = faces.copy()
        other[1] += 1
        parts, _, _ = motion.reproject(np, points, self.vis, faces, (prev, other))
        self.assertIn(0, parts[2])
        other[1] = faces[1]
        other[self.w] = -1
        parts, _, _ = motion.reproject(np, points, self.vis, faces, (prev, other))
        self.assertIn(0, parts[1])


if __name__ == "__main__":
    unittest.main()
