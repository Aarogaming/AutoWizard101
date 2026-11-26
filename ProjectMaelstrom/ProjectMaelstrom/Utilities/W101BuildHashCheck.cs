namespace ProjectMaelstrom.Utilities;

/// <summary>
/// One named Wizard101 executable build this checkout has reviewed. "Reviewed" means static
/// decompile/offset work has actually been done against this exact image, not merely that
/// Maelstrom has seen it run -- see the per-build citations below for what each one covers.
/// </summary>
internal sealed record ReviewedBuild(string ImageSha256, string Profile, string Note);

/// <summary>Outcome of checking one observed executable hash against the reviewed set.
/// Unreviewed is not a failure of this check -- it is the honest, fail-closed answer for a
/// build nobody has looked at yet.</summary>
internal sealed record BuildReviewResult(bool Reviewed, string ImageSha256, string? Profile, string Message,
    bool OwnerAccepted = false);

/// <summary>
/// The explicit "--check-hash" step: is the Wizard101 build currently running one this
/// checkout has reviewed? This is deliberately a pure function over an already-computed
/// image hash (see <see cref="GameTargetIdentity.ImageSha256"/> / <see cref="WizwalkerTarget"/>)
/// so it can run before, and independent of, any other live check -- it never reads game
/// memory or opens a process handle itself.
///
/// The reviewed set here mirrors the same build identities already load-bearing in
/// <c>tools/w101_ui_common.py</c>/<c>w101_ui_tree.py</c> (<c>CURRENT_IMAGE_SHA256</c>,
/// <c>ARCHIVED_LAYOUT_IMAGE_SHA256</c>, <c>REVIEWED_BUILD_20261118_SHA256</c>) -- this is a
/// read of the same facts from the C# side, not a second, independently-maintained list.
/// Adding an entry here is a deliberate, reviewed action (the eventual "--update-hash" step);
/// it must never happen automatically just because a new hash was observed.
/// </summary>
internal static class W101BuildHashCheck
{
    internal static readonly IReadOnlyList<ReviewedBuild> ReviewedBuilds =
    [
        new("544ab726ef7b920a5ccb67aa3d06b245db7e0012317d2fe7856d58c17c31cf7e", "r13-current",
            "Current reviewed Deimos/wizwalker-development build (tools/w101_ui_common.py CURRENT_IMAGE_SHA256)."),
        new("818dbe66037bcb6913a87ab4c2b5f77b0c4fad8d2d10bed921c9fe36ef7d1114", "r13-current",
            "2026-11-18 reviewed build; shares the r13-current UI-tree profile. Combat-field offsets for " +
            "this exact image are a separate, still-partial Gate-1/Gate-2 qualification " +
            "(see W101-COMBAT-LAYOUT-GATE1-818DBE66-01.md) -- a 'reviewed' hash here is not by itself a " +
            "claim that every reader's offsets are qualified for it."),
        new("d410a2463e7ff0e221d6d11ca10fa53de265abd17cacfba211f9eeca8ec8511a", "r15-archived",
            "Archived/historical layout (tools/w101_ui_common.py ARCHIVED_LAYOUT_IMAGE_SHA256)."),
    ];

    /// <summary>Builds the owner asked to be usable without a review. These are never "reviewed": --check-hash reports
    /// <c>Reviewed = false, OwnerAccepted = true</c>, so the fallback ladder keeps memory telemetry off while the UI-tree
    /// worker's own byte-signature checks decide whether the build is actually readable.</summary>
    internal static readonly IReadOnlyList<ReviewedBuild> OwnerAcceptedBuilds =
    [
        new("12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960", "r13-current",
            "Patched client observed 2026-11-24, accepted by the owner so Maelstrom is usable. No decompile diff or offset review exists; "
            + "the r13-current profile is borrowed, and only the UI-tree byte-signature checks stand between it and a changed hook site."),
    ];

    internal static BuildReviewResult Check(string imageSha256)
    {
        if (string.IsNullOrWhiteSpace(imageSha256))
            throw new ArgumentException("An image hash is required.", nameof(imageSha256));
        var match = ReviewedBuilds.FirstOrDefault(
            build => build.ImageSha256.Equals(imageSha256, StringComparison.OrdinalIgnoreCase));
        if (match is null)
        {
            var accepted = OwnerAcceptedBuilds.FirstOrDefault(
                build => build.ImageSha256.Equals(imageSha256, StringComparison.OrdinalIgnoreCase));
            if (accepted is not null)
                return new BuildReviewResult(false, imageSha256, accepted.Profile,
                    $"Owner-accepted, NOT reviewed ({accepted.Profile}): {accepted.Note}", OwnerAccepted: true);
        }
        return match is null
            ? new BuildReviewResult(false, imageSha256, null,
                $"Unreviewed build {imageSha256}. No static offset or UI-tree review exists for this " +
                "executable; live readers will fail closed until one is added here deliberately.")
            : new BuildReviewResult(true, imageSha256, match.Profile,
                $"Reviewed build ({match.Profile}): {match.Note}");
    }
}
