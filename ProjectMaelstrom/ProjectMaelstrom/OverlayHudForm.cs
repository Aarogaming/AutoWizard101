using System.Drawing;
using System.Windows.Forms;
using ProjectMaelstrom.Data;

namespace ProjectMaelstrom
{
    public class OverlayHudForm : Form
    {
        private readonly Label _titleLabel;
        private readonly Label _statusLabel;
        private readonly Label _playlistLabel;
        private IDisposable? _dataSubscription;

        public OverlayHudForm()
        {
            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false;
            TopMost = true;
            BackColor = Color.FromArgb(18, 24, 38);
            ForeColor = Color.Gold;
            Opacity = 0.9;
            StartPosition = FormStartPosition.Manual;
            Size = new Size(300, 140);

            _titleLabel = new Label
            {
                AutoSize = true,
                Location = new Point(12, 12),
                Font = new Font("Segoe UI", 10, FontStyle.Bold),
                Text = "SmartPlay HUD"
            };

            _statusLabel = new Label
            {
                AutoSize = true,
                Location = new Point(12, 44),
                Text = "Status: Idle"
            };

            _playlistLabel = new Label
            {
                AutoSize = true,
                Location = new Point(12, 68),
                Text = "Playlist: 0 items"
            };

            Controls.Add(_titleLabel);
            Controls.Add(_statusLabel);
            Controls.Add(_playlistLabel);
        }

        public void UpdateStatus(string statusText, int playlistCount)
        {
            _statusLabel.Text = $"Status: {statusText}";
            _playlistLabel.Text = $"Playlist: {playlistCount} item(s)";
        }

        internal void BindToDataHub(
            MaelstromDataHub hub,
            DataTopic topics = DataTopic.Context | DataTopic.Intent | DataTopic.Resources | DataTopic.Actions | DataTopic.Governance)
        {
            ArgumentNullException.ThrowIfNull(hub);
            _dataSubscription?.Dispose();
            UpdateFromDataBorrow(hub.Borrow());
            _dataSubscription = hub.SubscribeTopics(topics, ev =>
            {
                if (IsDisposed)
                {
                    return;
                }

                if (IsHandleCreated && InvokeRequired)
                {
                    BeginInvoke(new Action(() =>
                    {
                        if (!IsDisposed)
                        {
                            UpdateFromDataBorrow(ev.Borrow);
                        }
                    }));
                }
                else
                {
                    UpdateFromDataBorrow(ev.Borrow);
                }
            });
        }

        internal void UpdateFromDataBorrow(DataBorrow borrow)
        {
            ArgumentNullException.ThrowIfNull(borrow);
            string zone = borrow.ContextDomain?.Zone ?? borrow.Location ?? "Unknown";
            string dispatch = borrow.GovernanceDomain?.DispatchState ?? "Idle";
            string goal = borrow.IntentDomain?.ActiveQuestTarget ?? borrow.IntentDomain?.ProgressionStage ?? "None";
            string hp = borrow.ResourcesDomain is { } r ? $"{r.HealthRatio:P0}" : "-";
            string gold = borrow.ResourcesDomain is { } rg ? $"{rg.GoldCurrent}" : "-";

            _titleLabel.Text = $"Maelstrom · {zone} (e{borrow.TransitionEpoch})";
            _statusLabel.Text = $"Dispatch: {dispatch} · Goal: {goal}";
            _playlistLabel.Text = $"HP: {hp} · Gold: {gold} · Act: {borrow.ActionsDomain?.ActiveActionKind ?? "Idle"}";
        }

        protected override void OnFormClosed(FormClosedEventArgs e)
        {
            _dataSubscription?.Dispose();
            _dataSubscription = null;
            base.OnFormClosed(e);
        }
    }
}
