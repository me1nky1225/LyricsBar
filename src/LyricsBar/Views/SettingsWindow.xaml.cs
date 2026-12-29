using System.Diagnostics;
using System.Globalization;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using LyricsBar.Classes.Interop;
using LyricsBar.Classes.Services;
using LyricsBar.Classes.Utils;
using LyricsBar.Classes.Services.Lyrics;
using LyricsBar.Classes.Services.Lyrics.Presentation;
using LyricsBar.Classes.Settings;

namespace LyricsBar.Views;

/// <summary>
/// 精简版的设置窗口。原项目有 12 个设置页、一个可搜索的设置索引和一套分组滚动策略；
/// 精简版把真正会影响"任务栏歌词"的选项收在一页里，改动即时生效并落盘。
/// The trimmed build's settings window. The original had twelve settings pages, a searchable settings index, and a grouped
/// scroll policy; the trimmed build gathers the options that genuinely affect "taskbar lyrics" onto one page, applied and
/// persisted immediately.
/// </summary>
public partial class SettingsWindow : Window
{
    /// <summary>曲目信息字体下拉里"跟随歌词字体"那一项的显示名（保存时仍然写回 null）。/ Label of the "follow the lyric font" entry in the track-info font drop-down; it still saves back as null.</summary>
    private const string FollowLyricFontLabel = "跟随歌词字体";

    private readonly Action _redockRequested;
    private readonly Dictionary<string, System.Windows.Controls.CheckBox> _sourceChecks = new(StringComparer.Ordinal);
    private HwndSource? _hwndSource;
    private bool _loading;

    /// <summary>写启动项失败、把勾选框拨回去时置位，避免那次拨动再触发一次写入。/ Set while reverting the checkbox after a failed registry write, so the revert does not trigger another write.</summary>
    private bool _revertingStartupCheck;

    /// <summary>创建设置窗口。/ Creates the settings window.</summary>
    /// <param name="redockRequested">用户点击"重新停靠"时回调。/ Invoked when the user asks to re-dock.</param>
    public SettingsWindow(Action redockRequested)
    {
        _redockRequested = redockRequested ?? throw new ArgumentNullException(nameof(redockRequested));
        InitializeComponent();
        SettingsThemePolicy.ApplyThemeResources(
            Resources,
            SettingsThemePolicy.ResolveIsDark(SettingsManager.Current.SettingsTheme));

        // 标题栏与页头图标共用同一份嵌入的 LyricsBar.ico：取不到时标题栏由系统给默认图标，页头图片直接隐藏，
        // 两条路都不会因为图标缺失而打不开窗口。位图源由 AppIcon 从缓存的 Icon 转出，窗口与托盘互不影响。
        // The title bar and the header share one embedded LyricsBar.ico: when it is missing the title bar falls back to the
        // system default and the header image is simply hidden, so neither path can block the window from opening. The
        // bitmap source is converted by AppIcon from its cached Icon, so the window and the tray never disturb each other.
        var iconSource = AppIcon.LoadImageSource();
        Icon = iconSource;
        if (iconSource is not null)
            HeaderIcon.Source = iconSource;
        else
            HeaderIcon.Visibility = Visibility.Collapsed;

        SourceInitialized += OnSourceInitialized;
        Closed += OnWindowClosed;
        Loaded += (_, _) => SyncFontComboEditState();
        BuildSourceList();
        BuildColorPresetList();
        BuildFontFamilyList();
        BuildTrackInfoFontList();
        WireEvents();
        ApplyFrameRateMaxLabel();
        LoadFromSettings();

        // 首屏固定落在「显示」。XAML 里第一个导航项的 IsChecked="True" 会在解析期就触发 Checked，
        // 那时右侧的页面元素还没建出来，处理器只能什么都不做；这里在控件齐全之后再显式显示一次。
        // The first page is pinned to "display". The IsChecked="True" on the first nav item fires Checked during parsing,
        // when the pages on the right do not exist yet and the handler can only do nothing; this shows it once the
        // controls are all there.
        ShowPage(0);
    }

    /// <summary>
    /// 左栏导航切换。用 <see cref="RadioButton.Tag"/> 当页号，<c>GroupName</c> 保证互斥，因此这里只负责"显示哪一页"。
    /// Navigation in the left column. The page index rides in <see cref="RadioButton.Tag"/> and <c>GroupName</c> guarantees
    /// exclusivity, so this only has to decide which page is shown.
    /// </summary>
    private void OnNavChecked(object sender, RoutedEventArgs e)
    {
        // 解析期触发时右侧页面还不存在（见构造函数末尾的说明），直接忽略。
        if (PageDisplay is null)
            return;

        if (sender is RadioButton { Tag: string tag } && int.TryParse(tag, out var index))
            ShowPage(index);
    }

    private void OnThemeRadioChecked(object sender, RoutedEventArgs e)
    {
        if (_loading || PageDisplay is null)
            return;

        ApplyTheme();
        ApplyFromUi(nameof(AppSettings.SettingsTheme));
    }

    private SettingsThemeMode SelectedThemeMode => ThemeLightRadio.IsChecked == true
        ? SettingsThemeMode.Light
        : ThemeDarkRadio.IsChecked == true
            ? SettingsThemeMode.Dark
            : SettingsThemeMode.System;

    private void ApplyTheme()
    {
        var isDark = SettingsThemePolicy.ResolveIsDark(SelectedThemeMode);
        SettingsThemePolicy.ApplyThemeResources(Resources, isDark);
        SettingsThemePolicy.ApplyWindowFrameTheme(this, isDark);
    }

    private void OnSourceInitialized(object? sender, EventArgs e)
    {
        _hwndSource = PresentationSource.FromVisual(this) as HwndSource;
        _hwndSource?.AddHook(WndProc);
        SettingsThemePolicy.ApplyWindowFrameTheme(this, SettingsThemePolicy.ResolveIsDark(SelectedThemeMode));
    }

    private void OnWindowClosed(object? sender, EventArgs e)
    {
        _hwndSource?.RemoveHook(WndProc);
        _hwndSource = null;
    }

    private IntPtr WndProc(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam, ref bool handled)
    {
        // 系统深浅色切换时，处于「跟随系统」模式下立即刷新设置窗口的色板与标题栏。
        if (msg == NativeMethods.WM_SETTINGCHANGE &&
            lParam != IntPtr.Zero &&
            string.Equals(Marshal.PtrToStringUni(lParam), "ImmersiveColorSet", StringComparison.OrdinalIgnoreCase) &&
            SelectedThemeMode == SettingsThemeMode.System)
        {
            Dispatcher.BeginInvoke(ApplyTheme);
        }

        return IntPtr.Zero;
    }

    /// <summary>
    /// 「最高」那一项要写出这台机器实际的刷新率：写死一个数字，换到 60Hz 屏上就是错的，而这一档的全部意义就是"跟随显示器"。
    /// 刷新率在一次运行里不会变，所以只在窗口构造时写一次。
    /// The "max" entry has to name this machine's actual refresh rate: a hard-coded number would be wrong on a 60 Hz panel, and
    /// following the display is the whole point of the level. The refresh rate does not change during a run, so it is written
    /// once in the constructor.
    /// </summary>
    private void ApplyFrameRateMaxLabel()
    {
        var hz = DisplayRefreshRate.CurrentHz;
        FrameRateMaxItem.Content = $"最高（{hz} 帧/秒 · 跟随显示器）";
    }

    /// <summary>
    /// 只显示第 <paramref name="index"/> 页，并把滚动位置退回顶部——否则从长页切到短页会停在空白处。
    /// Shows only the page at <paramref name="index"/> and rewinds the scroll position to the top, otherwise switching from
    /// a long page to a short one leaves the view sitting in blank space.
    /// </summary>
    private void ShowPage(int index)
    {
        var pages = new FrameworkElement[]
        {
            PageDisplay,
            PageTypography,
            PageTrackInfo,
            PageLayout,
            PageSources,
            PageAdvanced
        };

        for (var i = 0; i < pages.Length; i++)
            pages[i].Visibility = i == index ? Visibility.Visible : Visibility.Collapsed;

        PageScroller.ScrollToTop();

        // 字体下拉是可编辑的，它的模板部件切换（见 SyncFontComboEditState）只能在页面真正可见、模板已应用之后做：
        // 该页初始是折叠的，窗口加载那一刻模板还没实例化，那里什么都找不到。
        // The font drop-down is editable and its template-part switch (see SyncFontComboEditState) can only happen once the
        // page is actually visible and the template is applied: the page starts collapsed, so at window load the template is
        // not instantiated yet and nothing can be found there.
        SyncFontComboEditState();
    }

    /// <summary>
    /// 可编辑下拉框的显隐切换。模板里 ContentSite 与 PART_EditableTextBox 同时存在：
    /// 可编辑时文本该由文本框承载（可打字、有光标），不可编辑时回到 ContentSite 显示选中项。
    /// ComboBox 类只承诺显隐 PART_EditableTextBox，ContentSite 的让位归模板作者负责；
    /// 而 XAML 的 Style Setter 不允许带 TargetName，触发器写不进模板里的内层 Grid，
    /// 所以放在这里、模板应用后统一做一次（这个下拉的可编辑状态是静态的，之后不会变）。
    /// Switches visibility for the editable combobox. The template holds ContentSite and PART_EditableTextBox side by side:
    /// while editable the text belongs to the box (typing, caret), otherwise ContentSite shows the selection. ComboBox only
    /// promises to toggle PART_EditableTextBox; vacating ContentSite is the template author's job. A Style setter cannot
    /// carry TargetName and triggers cannot reach the template's inner Grid, so this runs once after the template is applied —
    /// the editable state here is static and never changes afterwards.
    /// </summary>
    private void SyncFontComboEditState()
    {
        if (!FontFamilyCombo.IsEditable)
            return;

        // 页面折叠时模板没实例化，这里先强制应用一次，之后才找得到两个部件。
        // While the page is collapsed the template is not instantiated; force it once here so the two parts can be found.
        FontFamilyCombo.ApplyTemplate();

        if (FontFamilyCombo.Template.FindName("PART_EditableTextBox", FontFamilyCombo) is FrameworkElement editBox)
            editBox.Visibility = Visibility.Visible;
        if (FontFamilyCombo.Template.FindName("ContentSite", FontFamilyCombo) is FrameworkElement contentSite)
            contentSite.Visibility = Visibility.Collapsed;

        // 文本是在模板应用之前写进 ComboBox.Text 的，那时文本框还不存在，值没有推下来。
        // 可编辑下拉的文本由 ComboBox 自己维护，这里把当前值补一次，之后打字 / 选条目照旧由它同步。
        // The text was written into ComboBox.Text before the template existed, so nothing pushed it down to the box. The
        // editable drop-down owns that text; the current value is filled in here once, and typing or picking an entry keeps
        // synchronising it as usual.
        if (FontFamilyCombo.Template.FindName("PART_EditableTextBox", FontFamilyCombo) is System.Windows.Controls.TextBox box)
            box.Text = FontFamilyCombo.Text;
    }

    /// <summary>
    /// 用 <see cref="LyricsFontCatalog.Candidates"/> 这份精选清单填充字体下拉，而不是枚举系统里所有字体族。
    /// 枚举出来的清单是按字体名排序的，开头几十上百项全是图标字体（Marlett、Segoe MDL2 Assets 之类）和各种语言
    /// 补充字形，真正能拿来显示中文歌词的那几款要翻很久才看得到，用户往往以为下拉里没有可用字体。
    /// 下拉本身仍然是可编辑的，清单里没有的字体族直接在框里输入名字即可，所以这是一份"常用项靠前"的清单，不是白名单。
    /// Fills the font drop-down from <see cref="LyricsFontCatalog.Candidates"/> instead of enumerating every installed family.
    /// The enumerated list is sorted by family name, so it opens with dozens of icon faces (Marlett, Segoe MDL2 Assets and
    /// friends) and assorted language-pack faces, while the few families that actually render Chinese lyrics take a long scroll
    /// to reach — users concluded the drop-down held nothing usable. The drop-down stays editable, so a family outside the list
    /// is still typed in by name: this puts the common ones first, it is not a whitelist.
    /// </summary>
    private void BuildFontFamilyList()
    {
        // "跟随系统"那一项仍然排在最前：它是默认值，也是用户想回到系统字体时唯一要找的条目。
        var names = new List<string> { LyricsFontCatalog.SystemDefaultLabel };
        names.AddRange(LyricsFontCatalog.Candidates);

        FontFamilyCombo.ItemsSource = names;
    }

    /// <summary>
    /// 曲目信息块的字体下拉：第一项是"跟随歌词字体"，之后才是同一份 <see cref="LyricsFontCatalog.Candidates"/>。
    /// 与歌词字体下拉不同，这个下拉不可编辑：它的第一项本身就是"不单独指定"，没有"输入清单外的字体"这个需求，
    /// 而可编辑下拉要额外处理模板里的 ContentSite / PART_EditableTextBox 切换（见 <see cref="SyncFontComboEditState"/>）。
    /// 两项清单共用同一份候选，用户在两处看到的是同样的字体名。
    /// The track-info font drop-down: "follow the lyric font" first, then the same <see cref="LyricsFontCatalog.Candidates"/>.
    /// Unlike the lyric font drop-down this one is not editable: its first entry already means "do not specify a separate face",
    /// so typing a family outside the list is not a need, and an editable drop-down would additionally have to switch the
    /// template's ContentSite / PART_EditableTextBox pair (see <see cref="SyncFontComboEditState"/>). Both lists share one set of
    /// candidates, so the same family names appear in both places.
    /// </summary>
    private void BuildTrackInfoFontList()
    {
        var names = new List<string> { FollowLyricFontLabel };
        names.AddRange(LyricsFontCatalog.Candidates);

        TrackInfoFontCombo.ItemsSource = names;
    }

    private void BuildSourceList()
    {
        // 来源开关跟页面里其它开 / 关项一样是整行开关（见 XAML 的 SwitchBox）：它们在代码里创建，
        // 拿不到 XAML 里那个 Style="{StaticResource SwitchBox}"，所以在这里补上，否则这几个会退回圆圈复选框。
        // The source toggles are full-row switches like every other on/off item on the page (see SwitchBox in the XAML).
        // They are created in code and so do not get the Style="{StaticResource SwitchBox}" the XAML rows carry; it is set
        // here, otherwise these few would fall back to the circle checkbox.
        var switchStyle = (Style)FindResource("SwitchBox");
        var dividerStyle = (Style)FindResource("CardDivider");

        foreach (var sourceId in LyricsSourceCatalog.DefaultOrder)
        {
            if (SourcePanel.Children.Count > 0)
                SourcePanel.Children.Add(new Border { Style = dividerStyle });

            var check = new System.Windows.Controls.CheckBox
            {
                Content = LyricsSourceCatalog.GetDisplayName(sourceId),
                Tag = sourceId,
                Style = switchStyle
            };
            check.Checked += (_, _) => ApplyFromUi(nameof(AppSettings.LyricsSource));
            check.Unchecked += (_, _) => ApplyFromUi(nameof(AppSettings.LyricsSource));
            _sourceChecks[sourceId] = check;
            SourcePanel.Children.Add(check);
        }
    }

    /// <summary>
    /// 颜色预设色板：每个预设一个小方块，点一下就把它的 <c>#RRGGBB</c> 写进颜色输入框。
    /// 点击只做"填空"这一件事：颜色框自己的 TextChanged 已经负责校验、刷新预览并落盘，
    /// 在这里再走一遍同样的逻辑只会多出一条容易和那边跑偏的路径。
    /// 方块用 Border 而不是 Button：本文件的按钮模板会把背景跟着悬停 / 按下状态改色（对普通按钮是对的），
    /// 而色块的全部意义就是准确显示那个颜色，任何状态变色都会让人读错颜色。
    /// The colour-preset palette: one small square per preset, and clicking it writes that <c>#RRGGBB</c> into the colour box.
    /// The click does exactly one thing — fill the box: the box's own TextChanged already validates, refreshes the preview and
    /// persists, and repeating that here would add a second path free to drift away from it.
    /// The squares are Borders rather than Buttons because this file's button template recolours its background on hover and
    /// press (right for a real button), while a swatch exists precisely to show one colour accurately — any state tint makes
    /// the colour read wrong.
    /// </summary>
    private void BuildColorPresetList()
    {
        // 两块色板：歌词文字颜色与曲目信息文字颜色。同一份预设、同一套外观，只是填进不同的颜色框，
        // 所以走同一个方法而不是复制一遍 —— 加一个预设时两处自动同步。
        // Two palettes: the lyric colour and the track-info colour. Same presets and same look, only filling a different colour
        // box, so both go through this one method rather than a copy — adding a preset updates both places at once.
        FillColorPresetPanel(ColorPresetPanel, ColorBox);
        FillColorPresetPanel(TrackInfoColorPresetPanel, TrackInfoColorBox);
    }

    /// <param name="panel">放色块的容器。/ The container that receives the swatches.</param>
    /// <param name="target">点击后写入 <c>#RRGGBB</c> 的颜色框。/ The colour box a click writes <c>#RRGGBB</c> into.</param>
    private static void FillColorPresetPanel(Panel panel, System.Windows.Controls.TextBox target)
    {
        foreach (var preset in LyricsTextColorPalette.Presets)
        {
            var swatch = new Border
            {
                Width = 22,
                Height = 22,
                CornerRadius = new CornerRadius(4),
                // 描边是中性灰而不是预设色本身：纯白这类浅色在白色卡片上没有描边就完全看不见边界。
                // 下拉框 / 按钮用的也是同一个灰，卡片里不会多出一种孤立的中性色。
                // The hairline is neutral grey rather than the preset's own colour: a light preset such as pure white would be
                // invisible on the white card without it, and the same grey is what the comboboxes and buttons already use, so
                // the card gains no stray neutral tone.
                BorderThickness = new Thickness(1),
                Background = new SolidColorBrush((Color)ColorConverter.ConvertFromString(preset.Hex)),
                Margin = new Thickness(0, 0, 6, 6),
                Cursor = Cursors.Hand,
                ToolTip = preset.Name
            };
            swatch.SetResourceReference(Border.BorderBrushProperty, "SwatchBorderBrush");
            swatch.MouseLeftButtonDown += (_, _) => target.Text = preset.Hex;
            panel.Children.Add(swatch);
        }
    }

    private void WireEvents()
    {
        EnabledCheck.Checked += (_, _) => ApplyFromUi(nameof(AppSettings.LyricsEnabled));
        EnabledCheck.Unchecked += (_, _) => ApplyFromUi(nameof(AppSettings.LyricsEnabled));
        TwoLineCheck.Checked += (_, _) => ApplyFromUi();
        TwoLineCheck.Unchecked += (_, _) => ApplyFromUi();
        TrackInfoBlockCheck.Checked += (_, _) => ApplyFromUi();
        TrackInfoBlockCheck.Unchecked += (_, _) => ApplyFromUi();
        SyllableCheck.Checked += (_, _) => ApplyFromUi();
        SyllableCheck.Unchecked += (_, _) => ApplyFromUi();
        ProgressCheck.Checked += (_, _) => ApplyFromUi();
        ProgressCheck.Unchecked += (_, _) => ApplyFromUi();
        CoverCheck.Checked += (_, _) => ApplyFromUi();
        CoverCheck.Unchecked += (_, _) => ApplyFromUi();
        MouseControlCheck.Checked += (_, _) => ApplyFromUi();
        MouseControlCheck.Unchecked += (_, _) => ApplyFromUi();
        NoLyricsInfoCheck.Checked += (_, _) => ApplyFromUi();
        NoLyricsInfoCheck.Unchecked += (_, _) => ApplyFromUi();
        FixedWidthCheck.Checked += (_, _) => ApplyFromUi();
        FixedWidthCheck.Unchecked += (_, _) => ApplyFromUi();
        ShadowCheck.Checked += (_, _) => ApplyFromUi();
        ShadowCheck.Unchecked += (_, _) => ApplyFromUi();
        FontBoldCheck.Checked += (_, _) => ApplyFromUi();
        FontBoldCheck.Unchecked += (_, _) => ApplyFromUi();
        FontItalicCheck.Checked += (_, _) => ApplyFromUi();
        FontItalicCheck.Unchecked += (_, _) => ApplyFromUi();
        TrackInfoBoldCheck.Checked += (_, _) => ApplyFromUi();
        TrackInfoBoldCheck.Unchecked += (_, _) => ApplyFromUi();
        TrackInfoItalicCheck.Checked += (_, _) => ApplyFromUi();
        TrackInfoItalicCheck.Unchecked += (_, _) => ApplyFromUi();
        TrackInfoShadowCheck.Checked += (_, _) => ApplyFromUi();
        TrackInfoShadowCheck.Unchecked += (_, _) => ApplyFromUi();
        SoftwareRenderCheck.Checked += (_, _) => ApplyFromUi();
        SoftwareRenderCheck.Unchecked += (_, _) => ApplyFromUi();
        CompatibilityModeCheck.Checked += (_, _) => ApplyFromUi();
        CompatibilityModeCheck.Unchecked += (_, _) => ApplyFromUi();

        // 开机自启动不经过 AppSettings：启动项本身就在注册表里，注册表才是唯一事实，所以每次打开窗口都按它显示。
        // Autostart does not go through AppSettings: the startup entry lives in the registry, which is the single source of
        // truth, so the checkbox is re-read from it every time the window opens.
        StartWithWindowsCheck.Checked += (_, _) => ApplyStartupRegistration(enabled: true);
        StartWithWindowsCheck.Unchecked += (_, _) => ApplyStartupRegistration(enabled: false);

        FontSizeSlider.ValueChanged += (_, _) => { UpdateValueLabels(); ApplyFromUi(); };
        CharSpacingSlider.ValueChanged += (_, _) => { UpdateValueLabels(); ApplyFromUi(); };
        LineGapSlider.ValueChanged += (_, _) => { UpdateValueLabels(); ApplyFromUi(); };
        TrackInfoWidthSlider.ValueChanged += (_, _) => { UpdateValueLabels(); ApplyFromUi(); };
        TrackInfoFontScaleSlider.ValueChanged += (_, _) => { UpdateValueLabels(); ApplyFromUi(); };
        UnsungSlider.ValueChanged += (_, _) => { UpdateValueLabels(); ApplyFromUi(); };
        FixedWidthSlider.ValueChanged += (_, _) => { UpdateValueLabels(); ApplyFromUi(); };
        MaxWidthSlider.ValueChanged += (_, _) => { UpdateValueLabels(); ApplyFromUi(); };
        OffsetSlider.ValueChanged += (_, _) => { UpdateValueLabels(); ApplyFromUi(); };

        AlignCombo.SelectionChanged += (_, _) => ApplyFromUi();
        ConversionCombo.SelectionChanged += (_, _) => ApplyFromUi();
        BarAlignmentCombo.SelectionChanged += (_, _) => ApplyFromUi();
        SecondaryLineCombo.SelectionChanged += (_, _) => ApplyFromUi();
        MatchStrictnessCombo.SelectionChanged += (_, _) => ApplyFromUi();

        // 换渲染引擎要重建渲染器才生效，而重建是宿主的事：这里只落盘并提示用户点一次"重新停靠"。
        // Switching engines needs the renderer rebuilt, which is the host's business: this only persists the value and points
        // the user at the re-dock button.
        // 帧率改的是宿主推帧的节奏，不需要重下字体与颜色，所以不声明 propertyName（那会让取词层以为设置整体变了）。
        // The frame rate changes the host's frame cadence and nothing about fonts or colours, so no propertyName is declared
        // (which would make the retrieval layer treat it as a bulk settings change).
        FrameRateCombo.SelectionChanged += (_, _) => ApplyFromUi();

        RendererCombo.SelectionChanged += (_, _) =>
        {
            // 载入设置时给 SelectedIndex 赋值也会走到这里；那不是用户切换引擎，不能把提示打出来。
            // Assigning SelectedIndex while loading settings lands here too; that is not the user switching engines, and the
            // notice must not appear for it.
            if (_loading)
                return;

            ApplyFromUi(nameof(AppSettings.LyricsRendererEngine));
            StatusText.Text = "已切换歌词渲染引擎，点「重新停靠到任务栏」后生效。";
        };

        // 字体下拉可编辑：选中列表项立刻生效；手动输入则等焦点离开再落盘，
        // 免得每敲一个字符都写一次设置文件。
        // The font list is editable: picking an entry applies at once, while typed input waits for focus to leave so that every
        // keystroke does not rewrite the settings file.
        FontFamilyCombo.SelectionChanged += (_, _) => ApplyFromUi();
        FontFamilyCombo.LostFocus += (_, _) => ApplyFromUi();

        // 曲目信息字体下拉不可编辑，选中即生效，所以没有 FontFamilyCombo 那条"等焦点离开"的路径。
        // The track-info font drop-down is not editable, so picking an entry applies at once and there is no
        // FontFamilyCombo-style wait-for-focus path here.
        TrackInfoFontCombo.SelectionChanged += (_, _) => ApplyFromUi();

        ColorBox.TextChanged += (_, _) =>
        {
            UpdateColorPreview();
            ApplyFromUi();
        };

        // 曲目信息颜色框和歌词颜色框走同一条路：先刷预览再落盘，两个预览框由同一次调用一起更新。
        // The track-info colour box takes the same path as the lyric colour box: refresh the preview, then persist; one call
        // updates both previews.
        TrackInfoColorBox.TextChanged += (_, _) =>
        {
            UpdateColorPreview();
            ApplyFromUi();
        };

        RedockButton.Click += (_, _) =>
        {
            _redockRequested();
            StatusText.Text = "已重新查找任务栏并停靠。";
        };

        OpenFolderButton.Click += (_, _) =>
        {
            try
            {
                Process.Start(new ProcessStartInfo(SettingsManager.Directory) { UseShellExecute = true });
            }
            catch (Exception ex)
            {
                StatusText.Text = $"打开设置文件夹失败：{ex.Message}";
            }
        };

        ResetButton.Click += (_, _) =>
        {
            SettingsManager.Apply(new AppSettings(), resetScope: SettingsResetScope.All);
            LoadFromSettings();
            StatusText.Text = "已恢复默认设置。";
        };

        CloseButton.Click += (_, _) => Close();
    }

    /// <summary>
    /// 勾选 / 取消开机自启动。写注册表可能失败（被安全软件拦住等），失败时把勾选框拨回去并说明原因。
    /// Ticks / unticks the logon startup item. The registry write can fail (blocked by security software, for instance); on
    /// failure the checkbox is put back and the reason is shown.
    /// </summary>
    private void ApplyStartupRegistration(bool enabled)
    {
        if (_loading || _revertingStartupCheck)
            return;

        if (StartupRegistrationService.TrySetEnabled(enabled, out var error))
        {
            StatusText.Text = enabled
                ? "已加入登录启动项：下次登录 Windows 时会自动启动歌词栏。"
                : "已从登录启动项移除，下次登录不再自动启动。";
            return;
        }

        StatusText.Text = $"设置开机自启动失败：{error}";
        _revertingStartupCheck = true;
        StartWithWindowsCheck.IsChecked = !enabled;
        _revertingStartupCheck = false;
    }

    private void LoadFromSettings()
    {
        _loading = true;
        try
        {
            var s = SettingsManager.Current;

            EnabledCheck.IsChecked = s.LyricsEnabled;
            TwoLineCheck.IsChecked = s.TwoLineLyricsEnabled;
            TrackInfoBlockCheck.IsChecked = s.LyricsTrackInfoBlockEnabled;
            SyllableCheck.IsChecked = s.LyricsSyllableHighlightEnabled;
            ProgressCheck.IsChecked = s.LyricsProgressBarEnabled;
            CoverCheck.IsChecked = s.LyricsCoverArtEnabled;
            NoLyricsInfoCheck.IsChecked = s.LyricsShowTrackInfoWhenNoLyrics;
            MouseControlCheck.IsChecked = s.LyricsMouseControlEnabled;
            FixedWidthCheck.IsChecked = s.LyricsFixedWidthEnabled;
            ShadowCheck.IsChecked = s.LyricsTextShadowEnabled;
            FontBoldCheck.IsChecked = s.LyricsFontBold;
            FontItalicCheck.IsChecked = s.LyricsFontItalic;
            SoftwareRenderCheck.IsChecked = s.DisableWebView2Gpu;
            CompatibilityModeCheck.IsChecked = s.WebView2CompatibilityMode;

            // 启动项不在设置文件里：状态以注册表为准（用户可能在任务管理器里关过），_loading 保证这次赋值不会写回去。
            // The startup entry is not in the settings file: the registry decides (the user may have turned it off in Task
            // Manager), and _loading keeps this assignment from writing back.
            StartWithWindowsCheck.IsChecked = StartupRegistrationService.IsEnabled();

            FontSizeSlider.Value = s.LyricsFontSize;
            CharSpacingSlider.Value = s.LyricsCharacterSpacingPercent;
            LineGapSlider.Value = s.LyricsLineGapPercent;
            TrackInfoWidthSlider.Value = s.LyricsTrackInfoWidthDip;
            UnsungSlider.Value = s.LyricsUnsungOpacityPercent;
            FixedWidthSlider.Value = s.LyricsFixedWidthDip;
            MaxWidthSlider.Value = s.LyricsMaxWidthDip;
            OffsetSlider.Value = s.TaskbarOffsetDip;

            AlignCombo.SelectedIndex = s.LyricsTextAlignment switch
            {
                LyricsTextAlignment.Left => 1,
                LyricsTextAlignment.Right => 2,
                LyricsTextAlignment.Split => 3,
                _ => 0
            };

            ConversionCombo.SelectedIndex = s.LyricsChineseConversion switch
            {
                LyricsChineseConversionMode.SimplifiedToTraditional => 1,
                LyricsChineseConversionMode.TraditionalToSimplified => 2,
                _ => 0
            };

            BarAlignmentCombo.SelectedIndex = s.LyricsBarAlignment switch
            {
                LyricsBarAlignment.Left => 0,
                LyricsBarAlignment.Right => 2,
                _ => 1
            };

            RendererCombo.SelectedIndex = s.LyricsRendererEngine == LyricsRendererEngine.WebView2 ? 1 : 0;
            FrameRateCombo.SelectedIndex = (int)LyricsFrameRatePolicy.Normalize(s.LyricsFrameRate);

            SecondaryLineCombo.SelectedIndex = ResolveSecondaryLineIndex(s.LyricsSecondaryLine.Order);
            MatchStrictnessCombo.SelectedIndex = s.LyricsMatchStrictness switch
            {
                LyricsMatchStrictness.Strict => 2,
                LyricsMatchStrictness.Balanced => 1,
                _ => 0
            };

            FontFamilyCombo.Text = string.IsNullOrWhiteSpace(s.FontFamily) ? LyricsFontCatalog.SystemDefaultLabel : s.FontFamily;

            // 曲目信息块的字体：空 = 跟随歌词字体，落在第一项。候选清单里找不到保存的那款字体时也回退到第一项，
            // 不提示也不清空设置——这就是"这一版清单里没有当年选的那款字体"的正常退路。
            // Track-info font: blank means "follow the lyric font", which is entry 0. A saved family that is absent from the
            // candidate list also falls back to entry 0 without a notice or clearing the setting — that is the ordinary
            // fallback for "this build's list no longer carries the family that was picked".
            TrackInfoFontCombo.SelectedIndex = ResolveTrackInfoFontIndex(s.LyricsTrackInfoFontFamily);

            TrackInfoBoldCheck.IsChecked = s.LyricsTrackInfoFontBold;
            TrackInfoItalicCheck.IsChecked = s.LyricsTrackInfoFontItalic;
            TrackInfoShadowCheck.IsChecked = s.LyricsTrackInfoTextShadowEnabled;

            // 没保存过时属性是 0，而 0% 不是一档合法字号：按"没设过"处理成默认的 100%，再夹进滑块范围。
            // A never-saved property reads 0, and 0% is not a legal size, so it is treated as "unset" (the default 100%) and
            // the result is clamped into the slider's range.
            TrackInfoFontScaleSlider.Value = s.LyricsTrackInfoFontScalePercent > 0
                ? Math.Clamp(s.LyricsTrackInfoFontScalePercent, 50, 200)
                : 100;

            TrackInfoColorBox.Text = s.LyricsTrackInfoTextColor;

            ColorBox.Text = s.LyricsTextColor;

            switch (s.SettingsTheme)
            {
                case SettingsThemeMode.Light:
                    ThemeLightRadio.IsChecked = true;
                    break;
                case SettingsThemeMode.Dark:
                    ThemeDarkRadio.IsChecked = true;
                    break;
                default:
                    ThemeSystemRadio.IsChecked = true;
                    break;
            }

            // EnabledSourceIds 为 null 表示"从未配置"，也就是全部启用。
            var enabled = s.LyricsSource.EnabledSourceIds;
            foreach (var (sourceId, check) in _sourceChecks)
            {
                check.IsChecked = enabled is null || enabled.Contains(sourceId, StringComparer.Ordinal);
            }
        }
        finally
        {
            _loading = false;
        }

        UpdateValueLabels();
        UpdateColorPreview();
        ApplyTheme();
    }

    private void UpdateValueLabels()
    {
        FontSizeText.Text = ((int)FontSizeSlider.Value).ToString(CultureInfo.InvariantCulture);
        CharSpacingText.Text = ((int)CharSpacingSlider.Value).ToString(CultureInfo.InvariantCulture);
        LineGapText.Text = ((int)LineGapSlider.Value).ToString(CultureInfo.InvariantCulture);
        // 曲目信息宽度是唯一一个"0 有意义"的滑块：0 表示自适应，滑到最左边时显示"自适应"而不是光秃秃的 0，
        // 否则用户会以为这一档是"宽度为零、看不见了"。
        // The track-info width is the only slider where zero carries meaning: it means automatic, so the far-left position reads
        // "automatic" instead of a bare 0, which would look like "zero width, nothing visible".
        TrackInfoWidthText.Text = TrackInfoWidthSlider.Value <= 0
            ? "自适应"
            : ((int)TrackInfoWidthSlider.Value).ToString(CultureInfo.InvariantCulture);
        UnsungText.Text = ((int)UnsungSlider.Value).ToString(CultureInfo.InvariantCulture);
        FixedWidthText.Text = ((int)FixedWidthSlider.Value).ToString(CultureInfo.InvariantCulture);
        MaxWidthText.Text = ((int)MaxWidthSlider.Value).ToString(CultureInfo.InvariantCulture);
        OffsetText.Text = ((int)OffsetSlider.Value).ToString(CultureInfo.InvariantCulture);
        // 曲目信息字号是相对歌词字号的百分比，标签直接带 % 才不会让人以为是绝对磅值。
        // The track-info size is a percentage of the lyric size, so the label carries a % sign to stop it reading as an
        // absolute point size.
        TrackInfoFontScaleText.Text = $"{TrackInfoFontScaleSlider.Value:0}%";
    }

    private void UpdateColorPreview()
    {
        ColorPreview.Background = ResolveColorBrush(ColorBox.Text);
        TrackInfoColorPreview.Background = ResolveColorBrush(TrackInfoColorBox.Text);
    }

    /// <summary>
    /// 把颜色框里的文字解成一个预览画刷：空白或解析失败都给透明，也就是"这一项没设颜色"的空框样子。
    /// 曲目信息颜色留空本来就有含义（跟随歌词颜色），空白必须表现为空框而不是报错或涂成黑色。
    /// Parses the text of a colour box into a preview brush: blank or unparseable both give transparent, i.e. the empty-box
    /// look of "no colour set here". A blank track-info colour genuinely means "follow the lyric colour", so blank must read
    /// as an empty box rather than throw or be painted black.
    /// </summary>
    private static Brush ResolveColorBrush(string text)
    {
        try
        {
            var trimmed = text?.Trim();
            if (string.IsNullOrEmpty(trimmed))
                return Brushes.Transparent;

            return new SolidColorBrush((Color)ColorConverter.ConvertFromString(trimmed));
        }
        catch (Exception)
        {
            return Brushes.Transparent;
        }
    }

    /// <summary>
    /// 把界面上的值写回设置并落盘。声明 propertyName 是为了让取词层分辨"该重新联网取词"与"只需重绘"。
    /// Writes the UI values back into the settings and persists them. Declaring <paramref name="propertyName"/> lets the
    /// retrieval layer tell "refetch over the network" apart from "just repaint".
    /// </summary>
    private void ApplyFromUi(string? propertyName = null)
    {
        if (_loading)
            return;

        var s = SettingsManager.Current.Clone();

        s.LyricsEnabled = EnabledCheck.IsChecked == true;
        s.TwoLineLyricsEnabled = TwoLineCheck.IsChecked == true;
        s.LyricsTrackInfoBlockEnabled = TrackInfoBlockCheck.IsChecked == true;
        s.LyricsSyllableHighlightEnabled = SyllableCheck.IsChecked == true;
        s.LyricsProgressBarEnabled = ProgressCheck.IsChecked == true;
        s.LyricsCoverArtEnabled = CoverCheck.IsChecked == true;
        s.LyricsShowTrackInfoWhenNoLyrics = NoLyricsInfoCheck.IsChecked == true;
        s.LyricsMouseControlEnabled = MouseControlCheck.IsChecked == true;
        s.LyricsFixedWidthEnabled = FixedWidthCheck.IsChecked == true;
        s.LyricsTextShadowEnabled = ShadowCheck.IsChecked == true;
        s.LyricsFontBold = FontBoldCheck.IsChecked == true;
        s.LyricsFontItalic = FontItalicCheck.IsChecked == true;
        s.DisableWebView2Gpu = SoftwareRenderCheck.IsChecked == true;
        s.WebView2CompatibilityMode = CompatibilityModeCheck.IsChecked == true;

        // 两个降级开关都关掉，等于"我要回到默认渲染路径"，所以把程序自己记住的降级级别一并清零。
        // 否则它会继续沿用上次记住的重度降级，用户会觉得这些开关关不掉。
        // Turning both fallback switches off means "go back to the default rendering path", so the tier the app remembered is
        // reset too. Otherwise it keeps reusing the heavy fallback and the switches look like they cannot be turned off.
        if (!s.WebView2CompatibilityMode && !s.DisableWebView2Gpu)
            s.WebView2RendererTier = 0;

        s.LyricsFontSize = FontSizeSlider.Value;
        s.LyricsCharacterSpacingPercent = (int)CharSpacingSlider.Value;
        s.LyricsLineGapPercent = (int)LineGapSlider.Value;
        // 滑块下面是连续的 0..400，而规则只认"0 = 自适应"或 40..400：滑块停在 10/20/30 时按规则夹成 40，
        // 并把滑块自己推回 40，否则标签会一直显示用户选的 10 而实际生效的是 40。
        // The slider is continuous 0..400 while the rule only accepts "0 = automatic" or 40..400: a thumb resting on 10/20/30 is
        // clamped to 40 by the rule, and the slider is pushed back to 40 as well, otherwise the label would keep showing the 10
        // the user picked while 40 is what actually applies.
        var trackInfoWidthDip = LyricsTrackInfoWidthPolicy.NormalizeManual(TrackInfoWidthSlider.Value);
        s.LyricsTrackInfoWidthDip = trackInfoWidthDip;
        if (Math.Abs(trackInfoWidthDip - TrackInfoWidthSlider.Value) > 0.01)
            TrackInfoWidthSlider.Value = trackInfoWidthDip;
        s.LyricsUnsungOpacityPercent = (int)UnsungSlider.Value;
        s.LyricsFixedWidthDip = (int)FixedWidthSlider.Value;
        s.LyricsMaxWidthDip = MaxWidthSlider.Value;
        s.TaskbarOffsetDip = OffsetSlider.Value;

        s.LyricsTextAlignment = AlignCombo.SelectedIndex switch
        {
            1 => LyricsTextAlignment.Left,
            2 => LyricsTextAlignment.Right,
            3 => LyricsTextAlignment.Split,
            _ => LyricsTextAlignment.Center
        };

        s.LyricsChineseConversion = ConversionCombo.SelectedIndex switch
        {
            1 => LyricsChineseConversionMode.SimplifiedToTraditional,
            2 => LyricsChineseConversionMode.TraditionalToSimplified,
            _ => LyricsChineseConversionMode.None
        };

        s.LyricsBarAlignment = BarAlignmentCombo.SelectedIndex switch
        {
            0 => LyricsBarAlignment.Left,
            2 => LyricsBarAlignment.Right,
            _ => LyricsBarAlignment.Center
        };

        // 下拉的 0–4 与 LyricsFrameRate 的取值一一对应（见枚举声明），越界时归一化到标准档。
        // The drop-down's 0–4 maps one-to-one onto LyricsFrameRate (see the enum), and out-of-range falls back to standard.
        s.LyricsFrameRate = LyricsFrameRatePolicy.Normalize((LyricsFrameRate)Math.Clamp(FrameRateCombo.SelectedIndex, 0, 4));

        s.LyricsRendererEngine = RendererCombo.SelectedIndex == 1
            ? LyricsRendererEngine.WebView2
            : LyricsRendererEngine.Native;

        s.LyricsSecondaryLine = SecondaryLineCombo.SelectedIndex switch
        {
            1 => new LyricsSecondaryLineSettings([LyricsSecondaryLineMode.Romanization, LyricsSecondaryLineMode.Translation, LyricsSecondaryLineMode.NextLine]),
            2 => new LyricsSecondaryLineSettings([LyricsSecondaryLineMode.NextLine, LyricsSecondaryLineMode.Translation, LyricsSecondaryLineMode.Romanization]),
            _ => new LyricsSecondaryLineSettings([LyricsSecondaryLineMode.Translation, LyricsSecondaryLineMode.Romanization, LyricsSecondaryLineMode.NextLine])
        };

        s.LyricsMatchStrictness = MatchStrictnessCombo.SelectedIndex switch
        {
            2 => LyricsMatchStrictness.Strict,
            1 => LyricsMatchStrictness.Balanced,
            _ => LyricsMatchStrictness.Lenient
        };

        // "系统默认"是界面上的占位标签，不是字体名，落盘时必须写回 null，
        // 否则下次启动会去找一个叫"系统默认"的字体，找不到就退回默认字体，看起来像设置丢了。
        // "System default" is a UI label rather than a font name, so it must be written back as null; otherwise the next launch
        // looks for a font literally called "system default", falls back to the default, and the setting looks lost.
        var typedFont = FontFamilyCombo.Text?.Trim();
        s.FontFamily = string.IsNullOrEmpty(typedFont) ||
                       string.Equals(typedFont, LyricsFontCatalog.SystemDefaultLabel, StringComparison.Ordinal)
            ? null
            : typedFont;

        var color = ColorBox.Text.Trim();
        if (IsValidColor(color))
            s.LyricsTextColor = color;

        // 曲目信息块独立的那一套排版：字体下拉的第 0 项是"跟随歌词字体"这个界面占位标签，落盘必须写回 null；
        // 其余项本身就是字体族名，直接写回。字形与字号各一项，字号按规则夹到 50..200。
        // The track-info block's independent typography: entry 0 of the font drop-down is the "follow the lyric font" UI label
        // and must be written back as null, while every other entry already is a family name. Bold and italic map straight
        // through, and the scale is clamped to the 50..200 range the renderers accept.
        s.LyricsTrackInfoFontFamily = TrackInfoFontCombo.SelectedIndex > 0
            ? TrackInfoFontCombo.SelectedItem as string
            : null;
        s.LyricsTrackInfoFontBold = TrackInfoBoldCheck.IsChecked == true;
        s.LyricsTrackInfoFontItalic = TrackInfoItalicCheck.IsChecked == true;
        s.LyricsTrackInfoTextShadowEnabled = TrackInfoShadowCheck.IsChecked == true;
        s.LyricsTrackInfoFontScalePercent = Math.Clamp(TrackInfoFontScaleSlider.Value, 50, 200);

        // 曲目信息颜色沿用上面歌词颜色的同一套校验（IsValidColor / ColorConverter）：区别只在于空白是合法值，
        // 表示"跟随歌词颜色"，所以空白直接写回，非法输入则和歌词颜色一样不写回、保留上一次的有效值。
        // The track-info colour reuses the exact validation the lyric colour above uses (IsValidColor / ColorConverter). The one
        // difference is that blank is a legal value here and means "follow the lyric colour", so it is written back as-is,
        // while unparseable input is dropped just as the lyric colour drops it, keeping the last valid value.
        var trackInfoColor = TrackInfoColorBox.Text.Trim();
        if (string.IsNullOrEmpty(trackInfoColor) || IsValidColor(trackInfoColor))
            s.LyricsTrackInfoTextColor = trackInfoColor;

        var checkedIds = _sourceChecks
            .Where(pair => pair.Value.IsChecked == true)
            .Select(pair => pair.Key)
            .ToArray();

        // 全部勾选时写回 null，而不是列出六个 id：这样以后新增的歌词来源会自动启用。
        s.LyricsSource = new LyricsSourceSettings(
            checkedIds.Length == _sourceChecks.Count ? null : checkedIds);

        s.SettingsTheme = SelectedThemeMode;

        SettingsManager.Apply(s, propertyName);
    }

    private static bool IsValidColor(string value)
    {
        try
        {
            _ = (Color)ColorConverter.ConvertFromString(value);
            return true;
        }
        catch (Exception)
        {
            return false;
        }
    }

    /// <summary>
    /// 把保存的曲目信息字体族名映射回下拉索引：空白 = 跟随歌词字体（第 0 项），候选里找不到也回 0。
    /// 与 <see cref="BuildTrackInfoFontList"/> 填进去的清单一一对应（第 0 项是占位标签，候选从第 1 项开始）。
    /// Maps a saved track-info family name back to a drop-down index: blank means "follow the lyric font" (entry 0), and a
    /// family missing from the candidates also lands on 0. The index layout mirrors what <see cref="BuildTrackInfoFontList"/>
    /// fills in (entry 0 is the label, the candidates start at entry 1).
    /// </summary>
    private static int ResolveTrackInfoFontIndex(string? family)
    {
        if (string.IsNullOrWhiteSpace(family))
            return 0;

        var candidates = LyricsFontCatalog.Candidates;
        for (var i = 0; i < candidates.Count; i++)
        {
            if (string.Equals(candidates[i], family.Trim(), StringComparison.OrdinalIgnoreCase))
                return i + 1;
        }

        return 0;
    }

    /// <summary>
    /// 把存储的 Order 数组映射回下拉框索引。只认三种预设顺序，自定义顺序回退到 0（翻译优先）。
    /// Maps the stored Order array back to a combo-box index. Only the three preset orders are recognised; a custom order falls
    /// back to 0 (translation first).
    /// </summary>
    private static int ResolveSecondaryLineIndex(IReadOnlyList<LyricsSecondaryLineMode>? order)
    {
        if (order is null || order.Count == 0)
            return 0;

        if (order.Count >= 3 &&
            order[0] == LyricsSecondaryLineMode.Romanization &&
            order[1] == LyricsSecondaryLineMode.Translation &&
            order[2] == LyricsSecondaryLineMode.NextLine)
            return 1;

        if (order.Count >= 3 &&
            order[0] == LyricsSecondaryLineMode.NextLine &&
            order[1] == LyricsSecondaryLineMode.Translation &&
            order[2] == LyricsSecondaryLineMode.Romanization)
            return 2;

        return 0;
    }
}
