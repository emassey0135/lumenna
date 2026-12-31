#if os(iOS)
import AuthenticationServices
import LumennaApp
import UIKit

/// The page a service is signed in to on (`Opening.back`), in the system's own sheet: the person's
/// Safari, whose sign-ins it has and Lumenna sees nothing of. The address it comes back to is the app's
/// to read, and none is said where the person closed it.
@MainActor
final class SignInPage: NSObject, ASWebAuthenticationPresentationContextProviding {
    /// The one shown: the system closes a session let go of.
    private static var shown: SignInPage?

    private var session: ASWebAuthenticationSession?

    /// Shows the page of `opening`, which comes back to an address of the scheme `back`, and hands `came`
    /// that address, or none where it was closed.
    static func show(_ opening: LumennaApp.Opening, back: String, came: @escaping (String?) -> Void) {
        let last = shown
        shown = nil
        last?.session?.cancel()
        let page = SignInPage()
        guard let address = opening.addresses.first.flatMap(URL.init(string:)) else { return page.unopened(opening, came) }
        let session = ASWebAuthenticationSession(url: address, callbackURLScheme: back) { returned, _ in
            DispatchQueue.main.async {
                // One another took the place of has nothing left to say.
                guard shown === page else { return }
                shown = nil
                came(returned?.absoluteString)
            }
        }
        session.presentationContextProvider = page
        page.session = session
        shown = page
        if !session.start() {
            shown = nil
            page.unopened(opening, came)
        }
    }

    private func unopened(_ opening: LumennaApp.Opening, _ came: (String?) -> Void) {
        Announcer.say(opening.unopened)
        came(nil)
    }

    func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        let front = scenes.first { $0.activationState == .foregroundActive } ?? scenes.first
        return front?.keyWindow ?? front?.windows.first ?? ASPresentationAnchor()
    }
}
#endif
