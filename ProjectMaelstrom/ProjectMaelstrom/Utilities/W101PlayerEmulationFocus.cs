namespace ProjectMaelstrom.Utilities;

/// <summary>Correlates focus loss with operator activity. A loss without recent
/// operator activity is eligible for one ordinary Windows foreground request.</summary>
internal sealed class W101PlayerEmulationFocus
{
    internal const int QuietMilliseconds = 5000;
    private const int IntentWindowMilliseconds = 1500;
    private readonly object _gate = new();
    private bool _wasFocused, _waitForOperator;
    private long _interruptionWindow;
    private double _lostAt, _contactAtLoss, _lastObservation;

    internal bool Observe(W101ControlReadiness state, double lastOperatorContact, bool releasedCheckpoint = false)
    {
        lock (_gate)
        {
            if (state.NowMs < _lastObservation) return false;
            _lastObservation = state.NowMs;
            if (state.Ready)
            {
                _wasFocused = true;
                _waitForOperator = false;
                _interruptionWindow = 0;
                return false;
            }
            if (state.ForegroundHandle == state.TargetHandle && state.Code == "window-switch-modifier-held")
                return false;
            if (!_wasFocused || _waitForOperator) return false;
            if (!Eligible(state) || !double.IsFinite(lastOperatorContact))
            {
                _waitForOperator = true;
                return false;
            }
            if (_interruptionWindow == 0)
            {
                _interruptionWindow = state.ForegroundHandle;
                _lostAt = state.NowMs;
                _contactAtLoss = lastOperatorContact;
                _waitForOperator = state.SwitchModifierHeld || state.NowMs - lastOperatorContact < IntentWindowMilliseconds;
                return false;
            }
            if (state.ForegroundHandle != _interruptionWindow || lastOperatorContact != _contactAtLoss ||
                state.SwitchModifierHeld || state.NowMs < _lostAt)
                _waitForOperator = true;
            if (_waitForOperator || !releasedCheckpoint || state.NowMs - _lostAt < QuietMilliseconds)
                return false;
            _waitForOperator = true;
            return true;
        }
    }

    internal static bool Eligible(W101ControlReadiness state) =>
        state.Code == "target-not-foreground" && state.ForegroundHandle != 0 &&
        (state with { ForegroundHandle = state.TargetHandle, SwitchModifierHeld = false }).Ready;
}
