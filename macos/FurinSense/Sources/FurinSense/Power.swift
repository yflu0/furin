import CoreGraphics
import Foundation
import IOKit.pwr_mgt

func powerTest() throws -> [String: Any] {
    var assertion = IOPMAssertionID(0)
    let result = IOPMAssertionCreateWithName(kIOPMAssertionTypePreventUserIdleSystemSleep as CFString,
                                             IOPMAssertionLevel(kIOPMAssertionLevelOn),
                                             "FurinSense power-test" as CFString, &assertion)
    guard result == kIOReturnSuccess else { throw SpikeError("assertion_create_failed") }
    // Leave a sampling interval for an independent pmset check.
    Thread.sleep(forTimeInterval: 3)
    let released = IOPMAssertionRelease(assertion)
    guard released == kIOReturnSuccess else { throw SpikeError("assertion_release_failed") }

    guard let session = CGSessionCopyCurrentDictionary() as? [String: Any]
    else { throw SpikeError("session_unavailable") }
    let locked = session["CGSSessionScreenIsLocked"] as? Bool
    return ["created": true, "released": true, "lock_key_present": locked != nil,
            "screen_locked": locked ?? false]
}
