package com.nexa.mobile

import android.text.InputType
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ProtectedFieldTest {
    @Test fun protectedFieldsDoNotRequireKeyboardFocus() {
        assertTrue(protectedField(InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD, false))
        assertTrue(protectedField(InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_VARIATION_PASSWORD, true))
        for (hint in listOf("card_number", "cc-csc", "CVV", "支付密码", "验证码", "one time code")) {
            assertTrue(protectedField(0, true, null, hint))
        }
        assertFalse(protectedField(0, true, "Search notes"))
        assertFalse(protectedField(0, false, "Change password"))
    }
}
