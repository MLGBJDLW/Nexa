package com.nexa.mobile

import android.text.InputType

// Never inspect a field's contents to decide whether to expose it.
private val sensitiveHint = Regex(
    "password|passcode|passphrase|ccnumber|cardnumber|creditcard|cccsc|ccexp|cvv|cvc|securitycode|onetimecode|银行卡|信用卡|卡号|验证码|安全码|密码|口令|パスワード|비밀번호|passwort|contraseña|motdepasse|пароль",
    RegexOption.IGNORE_CASE,
)
internal fun protectedField(inputType: Int, editable: Boolean, vararg hints: CharSequence?): Boolean {
    val variation = inputType and InputType.TYPE_MASK_VARIATION
    val password = when (inputType and InputType.TYPE_MASK_CLASS) {
        InputType.TYPE_CLASS_TEXT -> variation in listOf(InputType.TYPE_TEXT_VARIATION_PASSWORD,
            InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD, InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD)
        InputType.TYPE_CLASS_NUMBER -> variation == InputType.TYPE_NUMBER_VARIATION_PASSWORD
        else -> false
    }
    return password || (editable && hints.any { hint ->
        hint != null && sensitiveHint.containsMatchIn(hint.take(256).filter { it.isLetterOrDigit() })
    })
}
