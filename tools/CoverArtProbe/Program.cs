using System.IO;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using LyricsBar.Classes.Services;
using Windows.Storage.Streams;

// Feed synthetic images through the same WinRT stream and JPEG conversion as media thumbnails.
foreach (var (width, height, expectedWidth, expectedHeight) in new[]
{
    (1024, 512, 128, 64), (512, 1024, 64, 128), (512, 512, 128, 128), (48, 32, 48, 32)
})
{
    var source = BitmapSource.Create(width, height, 96, 96, PixelFormats.Bgr32,
        null, new byte[width * height * 4], width * 4);
    var encoder = new PngBitmapEncoder();
    encoder.Frames.Add(BitmapFrame.Create(source));
    using var png = new MemoryStream();
    encoder.Save(png);
    using var stream = new InMemoryRandomAccessStream();
    using (var writer = new DataWriter(stream.GetOutputStreamAt(0)))
    {
        writer.WriteBytes(png.ToArray());
        await writer.StoreAsync();
    }

    var uri = await CoverArtLoader.LoadDataUriAsync(RandomAccessStreamReference.CreateFromStream(stream));
    const string prefix = "data:image/jpeg;base64,";
    if (!uri.StartsWith(prefix, StringComparison.Ordinal))
        throw new InvalidDataException("Missing JPEG");
    using var jpeg = new MemoryStream(Convert.FromBase64String(uri[prefix.Length..]));
    var frame = BitmapFrame.Create(jpeg);
    Console.WriteLine($"{width}×{height} → {frame.PixelWidth}×{frame.PixelHeight}");
    if (frame.PixelWidth != expectedWidth || frame.PixelHeight != expectedHeight)
        throw new InvalidDataException("Unexpected size");
}

using var oversized = new InMemoryRandomAccessStream { Size = 16 * 1024 * 1024 + 1 };
if (await CoverArtLoader.LoadDataUriAsync(RandomAccessStreamReference.CreateFromStream(oversized)) != "" ||
    await CoverArtLoader.LoadDataUriAsync(null) != "")
    throw new InvalidDataException("Oversized or missing thumbnail was accepted");
Console.WriteLine("RESULT: PASS");
