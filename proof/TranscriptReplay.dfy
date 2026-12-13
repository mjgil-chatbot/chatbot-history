module TranscriptReplay {
  datatype Message = Message(user: bool, content: int)
  datatype Turn = Turn(id: nat, messages: seq<Message>)
  datatype Event = Open(id: nat) | Add(id: nat, message: Message) | Other
  datatype View = View(turns: seq<Turn>, count: nat, version: nat)

  ghost function Count(turns: seq<Turn>): nat {
    if |turns| == 0 then 0 else |turns[0].messages| + Count(turns[1..])
  }

  // The adapter updates the first matching turn, or ignores a message for an
  // absent turn. Other event fields, including time, travel with each value.
  ghost function AddMessage(turns: seq<Turn>, id: nat, message: Message): (next: seq<Turn>)
    ensures |next| == |turns|
  {
    if |turns| == 0 then turns
    else if turns[0].id == id then [turns[0].(messages := turns[0].messages + [message])] + turns[1..]
    else [turns[0]] + AddMessage(turns[1..], id, message)
  }

  ghost function Step(view: View, event: Event): (next: View)
    ensures next.count == Count(next.turns)
    ensures next.version == view.version + 1
  {
    var turns := match event
      case Open(id) => view.turns + [Turn(id, [])]
      case Add(id, message) => AddMessage(view.turns, id, message)
      case Other => view.turns;
    View(turns, Count(turns), view.version + 1)
  }

  ghost function Replay(view: View, events: seq<Event>): (next: View)
    requires view.count == Count(view.turns)
    ensures next.count == Count(next.turns)
    ensures next.version == view.version + |events|
    decreases |events|
  {
    if |events| == 0 then view else Replay(Step(view, events[0]), events[1..])
  }

  lemma ReplayAcrossBatches(view: View, prefix: seq<Event>, suffix: seq<Event>)
    requires view.count == Count(view.turns)
    ensures Replay(view, prefix + suffix) == Replay(Replay(view, prefix), suffix)
    decreases |prefix|
  {
    if |prefix| > 0 {
      assert (prefix + suffix)[0] == prefix[0];
      assert (prefix + suffix)[1..] == prefix[1..] + suffix;
      ReplayAcrossBatches(Step(view, prefix[0]), prefix[1..], suffix);
    } else {
      assert prefix == [];
      assert prefix + suffix == suffix;
    }
  }
}
