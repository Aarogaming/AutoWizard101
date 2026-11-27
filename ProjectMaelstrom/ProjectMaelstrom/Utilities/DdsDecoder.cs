using System.Drawing.Imaging;
using System.Runtime.InteropServices;

namespace ProjectMaelstrom.Utilities;

/// <summary>Decodes the top mip level of a DDS texture (DXT1, DXT3, DXT5 or uncompressed 32-bit) into a
/// 32bpp ARGB bitmap. Used to read reference art from installed game archives (read-only); returns null for
/// anything malformed or unsupported rather than guessing.</summary>
internal static class DdsDecoder
{
    private const int HeaderSize = 128;
    private const int MaximumSide = 4096;

    internal static Bitmap? Decode(byte[] dds)
    {
        if (dds.Length < HeaderSize || dds[0] != 'D' || dds[1] != 'D' || dds[2] != 'S' || dds[3] != ' ') return null;
        int height = BitConverter.ToInt32(dds, 12), width = BitConverter.ToInt32(dds, 16);
        if (width is < 1 or > MaximumSide || height is < 1 or > MaximumSide) return null;
        var flags = BitConverter.ToUInt32(dds, 80);
        var fourCc = System.Text.Encoding.ASCII.GetString(dds, 84, 4);
        var pixels = new uint[width * height];
        var ok = (flags & 0x4) != 0 ? fourCc switch
        {
            "DXT1" => Blocks(dds, width, height, 8, pixels, DecodeDxt1),
            "DXT3" => Blocks(dds, width, height, 16, pixels, DecodeDxt3),
            "DXT5" => Blocks(dds, width, height, 16, pixels, DecodeDxt5),
            _ => false
        } : Uncompressed(dds, width, height, pixels);
        if (!ok) return null;
        var bitmap = new Bitmap(width, height, PixelFormat.Format32bppArgb);
        var data = bitmap.LockBits(new Rectangle(0, 0, width, height), ImageLockMode.WriteOnly, PixelFormat.Format32bppArgb);
        try
        {
            for (int y = 0; y < height; y++)
                Marshal.Copy((int[])(object)pixels, y * width, data.Scan0 + y * data.Stride, width);
        }
        finally { bitmap.UnlockBits(data); }
        return bitmap;
    }

    private delegate void BlockDecoder(byte[] source, int offset, uint[] block);

    private static bool Blocks(byte[] dds, int width, int height, int blockBytes, uint[] pixels, BlockDecoder decode)
    {
        int across = (width + 3) / 4, down = (height + 3) / 4;
        if ((long)HeaderSize + (long)across * down * blockBytes > dds.Length) return false;
        var block = new uint[16];
        for (int by = 0; by < down; by++)
            for (int bx = 0; bx < across; bx++)
            {
                decode(dds, HeaderSize + (by * across + bx) * blockBytes, block);
                for (int i = 0; i < 16; i++)
                {
                    int x = bx * 4 + i % 4, y = by * 4 + i / 4;
                    if (x < width && y < height) pixels[y * width + x] = block[i];
                }
            }
        return true;
    }

    private static bool Uncompressed(byte[] dds, int width, int height, uint[] pixels)
    {
        if (BitConverter.ToInt32(dds, 88) != 32 || HeaderSize + (long)width * height * 4 > dds.Length) return false;
        uint r = BitConverter.ToUInt32(dds, 92), g = BitConverter.ToUInt32(dds, 96), b = BitConverter.ToUInt32(dds, 100),
            a = BitConverter.ToUInt32(dds, 104);
        for (int i = 0; i < pixels.Length; i++)
        {
            var value = BitConverter.ToUInt32(dds, HeaderSize + i * 4);
            pixels[i] = Argb(a == 0 ? 255 : Channel(value, a), Channel(value, r), Channel(value, g), Channel(value, b));
        }
        return true;
    }

    private static int Channel(uint value, uint mask)
    {
        if (mask == 0) return 0;
        var shift = System.Numerics.BitOperations.TrailingZeroCount(mask);
        var max = mask >> shift;
        return (int)(((value & mask) >> shift) * 255 / max);
    }

    private static uint Argb(int a, int r, int g, int b) => (uint)(a << 24 | r << 16 | g << 8 | b);

    private static void Palette(byte[] s, int offset, bool dxt1, Span<uint> colors)
    {
        int c0 = BitConverter.ToUInt16(s, offset), c1 = BitConverter.ToUInt16(s, offset + 2);
        (int R, int G, int B) Expand(int c) => ((c >> 11 & 31) * 255 / 31, (c >> 5 & 63) * 255 / 63, (c & 31) * 255 / 31);
        var (r0, g0, b0) = Expand(c0);
        var (r1, g1, b1) = Expand(c1);
        colors[0] = Argb(255, r0, g0, b0);
        colors[1] = Argb(255, r1, g1, b1);
        if (!dxt1 || c0 > c1)
        {
            colors[2] = Argb(255, (2 * r0 + r1) / 3, (2 * g0 + g1) / 3, (2 * b0 + b1) / 3);
            colors[3] = Argb(255, (r0 + 2 * r1) / 3, (g0 + 2 * g1) / 3, (b0 + 2 * b1) / 3);
        }
        else
        {
            colors[2] = Argb(255, (r0 + r1) / 2, (g0 + g1) / 2, (b0 + b1) / 2);
            colors[3] = 0;   // transparent black
        }
    }

    private static void ColorIndices(byte[] s, int offset, bool dxt1, uint[] block)
    {
        Span<uint> colors = stackalloc uint[4];
        Palette(s, offset, dxt1, colors);
        var bits = BitConverter.ToUInt32(s, offset + 4);
        for (int i = 0; i < 16; i++) block[i] = colors[(int)(bits >> (2 * i) & 3)];
    }

    private static void DecodeDxt1(byte[] s, int offset, uint[] block) => ColorIndices(s, offset, dxt1: true, block);

    private static void DecodeDxt3(byte[] s, int offset, uint[] block)
    {
        ColorIndices(s, offset + 8, dxt1: false, block);
        var alpha = BitConverter.ToUInt64(s, offset);
        for (int i = 0; i < 16; i++) block[i] = block[i] & 0x00FFFFFF | (uint)((alpha >> (4 * i) & 15) * 17) << 24;
    }

    private static void DecodeDxt5(byte[] s, int offset, uint[] block)
    {
        ColorIndices(s, offset + 8, dxt1: false, block);
        int a0 = s[offset], a1 = s[offset + 1];
        Span<int> alphas = stackalloc int[8];
        alphas[0] = a0;
        alphas[1] = a1;
        for (int i = 2; i < 8; i++)
            alphas[i] = a0 > a1 ? ((8 - i) * a0 + (i - 1) * a1) / 7 : i < 6 ? ((6 - i) * a0 + (i - 1) * a1) / 5 : i == 6 ? 0 : 255;
        ulong bits = 0;
        for (int i = 0; i < 6; i++) bits |= (ulong)s[offset + 2 + i] << (8 * i);
        for (int i = 0; i < 16; i++) block[i] = block[i] & 0x00FFFFFF | (uint)alphas[(int)(bits >> (3 * i) & 7)] << 24;
    }
}
