package com.nexa.mobile

import android.graphics.Typeface
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.style.StyleSpan
import android.text.style.TypefaceSpan

/** Render common Markdown as native text. Screen answers never load HTML, links or remote media. */
internal object ScreenAnswer {
    private val inline = Regex("""(\*\*[^*\n]+\*\*|`[^`\n]+`)""")
    fun format(text: String): CharSequence {
        val result = SpannableStringBuilder()
        var codeBlock = false
        text.lineSequence().forEach { line ->
            if (line.startsWith("```")) {
                codeBlock = !codeBlock
                return@forEach
            }
            if (result.isNotEmpty()) result.append('\n')
            val start = result.length
            if (codeBlock) {
                result.append(line)
                result.setSpan(TypefaceSpan("monospace"), start, result.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            } else {
                val heading = line.takeWhile { it == '#' }.length
                val value = when {
                    heading in 1..6 && line.getOrNull(heading) == ' ' -> line.drop(heading + 1)
                    line.startsWith("- ") || line.startsWith("* ") -> "• " + line.drop(2)
                    else -> line
                }
                var cursor = 0
                for (match in inline.findAll(value)) {
                    result.append(value, cursor, match.range.first)
                    val offset = result.length
                    val bold = match.value.startsWith("**")
                    result.append(if (bold) match.value.drop(2).dropLast(2) else match.value.drop(1).dropLast(1))
                    val span = if (bold) StyleSpan(Typeface.BOLD) else TypefaceSpan("monospace")
                    result.setSpan(span, offset, result.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                    cursor = match.range.last + 1
                }
                result.append(value, cursor, value.length)
                if (heading in 1..6 && line.getOrNull(heading) == ' ') result.setSpan(StyleSpan(Typeface.BOLD), start, result.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            }
        }
        return result
    }
}
