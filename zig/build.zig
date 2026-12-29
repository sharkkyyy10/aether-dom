const std = @import("std");

/// Builds the static library that `crates/aether-core/build.rs` links.
pub fn build(b: *std.Build) void {
    const target = b.standardTargetOptions(.{});
    const optimize = b.standardOptimizeOption(.{});
    const module = b.createModule(.{
        .root_source_file = b.path("scan.zig"),
        .target = target,
        .optimize = optimize,
        // Rust links position-independent executables.
        .pic = true,
        .strip = true,
    });
    const lib = b.addLibrary(.{ .linkage = .static, .name = "aether_scan", .root_module = module });
    lib.bundle_compiler_rt = true;
    b.installArtifact(lib);

    const tests = b.addTest(.{ .root_module = b.createModule(.{
        .root_source_file = b.path("scan.zig"),
        .target = target,
        .optimize = optimize,
    }) });
    b.step("test", "Run the unit tests").dependOn(&b.addRunArtifact(tests).step);
}
