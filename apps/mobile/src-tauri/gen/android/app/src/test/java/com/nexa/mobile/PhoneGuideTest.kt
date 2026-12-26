package com.nexa.mobile

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PhoneGuideTest {
    @Test fun cleanupOnlyOwnsTheCompletedLocalGuide() {
        assertTrue(ownsPhoneGuideRelease("a", "a", null))
        assertFalse(ownsPhoneGuideRelease("a", "b", null))
        assertFalse(ownsPhoneGuideRelease("a", null, null))
        assertFalse(ownsPhoneGuideRelease("a", "a", "office"))
        assertFalse(ownsPhoneGuideRelease(null, null, null))
    }

    @Test fun onlyRecentVisibleApplicationNodesAreEligibleForGuidance() {
        assertTrue(eligibleForPhoneGuide("com.android.deskclock",false,840))
        for (name in listOf("","com.android.systemui","com.android.settings","com.google.android.permissioncontroller","com.android.packageinstaller")) {
            assertFalse(eligibleForPhoneGuide(name,false,200))
        }
        assertFalse(eligibleForPhoneGuide("demo",true,500))
        assertFalse(eligibleForPhoneGuide("demo",false,24001))
        assertFalse(eligibleForPhoneGuide("demo",false,-1))
    }
}
