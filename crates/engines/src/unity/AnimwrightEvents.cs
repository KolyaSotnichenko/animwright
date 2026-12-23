using System;
using UnityEngine;
using UnityEngine.Events;

/// <summary>Tells the game about the moments that Animwright's clips promise.</summary>
[DisallowMultipleComponent]
public class AnimwrightEvents : MonoBehaviour
{
    [Serializable]
    public class NamedEvent : UnityEvent<string> { }

    /// <summary>
    /// "Hit" when a strike lands, and "Step_L" or "Step_R" when that foot comes down.
    /// </summary>
    public NamedEvent onEvent = new NamedEvent();

    // Animation events of the clips call this by its name.
    void OnAnimwrightEvent(string what)
    {
        onEvent.Invoke(what);
    }
}
