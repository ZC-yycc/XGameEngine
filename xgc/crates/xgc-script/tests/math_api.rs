use std::cell::RefCell;
use std::rc::Rc;

use xgc_script::{LuaHost, ScriptView};

fn mounted_host() -> LuaHost {
    LuaHost::with_commands_and_view(
        Default::default(),
        Rc::new(RefCell::new(ScriptView::default())),
        0,
    )
    .unwrap()
}

#[test]
fn mounted_math_uses_the_public_vector_and_scalar_contract() {
    mounted_host()
        .run(
            "math_contract.lua",
            r#"
local function expect(v, x, y, z)
    assert(v.x == x and v.y == y and v.z == z, '向量分量不符')
end

local p = vec2(2, -4)
assert(p.x == 2 and p.y == -4 and p.z == nil)
local a, b = vec3(3, 4, 0), vec3(0, 0, 12)
assert(vlength(a) == 5 and vlength_squared(a) == 25)
assert(vdistance_to(a, b) == 13 and vdot(a, b) == 0)
expect(vadd(a, b), 3, 4, 12)
expect(vsub(a, b), 3, 4, -12)
expect(vcross(a, b), 48, -36, 0)
expect(vmul(a, -2), -6, -8, 0)
expect(vlerp(a, b, 0.5), 1.5, 2, 6)
expect(vlerp(a, b, -2), 3, 4, 0)
expect(vlerp(a, b, 2), 0, 0, 12)
expect(vnormalized(vec3(5, 0, 0)), 1, 0, 0)
expect(vnormalized(vec3(1e-7, 0, 0)), 0, 0, 0)
expect(vnormalized({}), 0, 0, 0)
expect(vadd({x = 2, y = false}, p), 4, -4, 0)
assert(vtostring(a) == '(3.000, 4.000, 0.000)')
assert(clamp(-4, -1, 2) == -1 and clamp(4, -1, 2) == 2)
assert(clamp(0, -1, 2) == 0 and clamp(1, 2, 2) == 2)
assert(lerpf(-1, 3, 0.25) == 0 and lerpf(-1, 3, 2) == 3 and lerpf(-1, 3, -2) == -1)
assert(math.abs(deg_to_rad(90) - math.pi / 2) < 1e-6)
assert(math.abs(rad_to_deg(math.pi) - 180) < 1e-5)
"#,
        )
        .unwrap();
}

#[test]
fn invalid_clamp_bounds_report_a_lua_error_without_breaking_the_host() {
    let host = mounted_host();
    let error = host.run("bad_bounds.lua", "clamp(1, 2, 0)").unwrap_err();
    assert!(error.contains("clamp 的下界"), "{error}");
    let error = host
        .run("nan_bounds.lua", "clamp(1, 0, 0 / 0)")
        .unwrap_err();
    assert!(error.contains("clamp 的下界"), "{error}");
    assert_eq!(host.eval::<f32>("return clamp(1, 0, 2)").unwrap(), 1.0);
}
