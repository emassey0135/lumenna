import LumennaApp

extension LumennaApp.Place {
    /// What tells one place from another, the core's: `place:project:<uuid>`, as its sidebar row
    /// is keyed. A place's value holds its name too, for its title, so the same project renamed
    /// is another value, and two projects of one name differ only here. Places are compared by
    /// this, never whole.
    var key: String { LumennaApp.sidebarKey(kind: .place(self)) }

    /// Whether `other` is this place, whatever either is called.
    func isSame(as other: LumennaApp.Place?) -> Bool { key == other?.key }
}
