package com.csqtt.client

internal data class VkModeSelection(
    val authMode: String,
    val hashMode: String,
)

internal fun normalizeVkModeSelection(
    requestedAuthMode: String?,
    requestedHashMode: String?,
    hasVkToken: Boolean,
): VkModeSelection {
    val authMode = when (requestedAuthMode) {
        CsqttConstants.VkAuth.MODE_CAPTCHA -> CsqttConstants.VkAuth.MODE_CAPTCHA
        CsqttConstants.VkAuth.MODE_AUTO_JS -> CsqttConstants.VkAuth.MODE_AUTO_JS
        else -> CsqttConstants.VkAuth.MODE_CALLS
    }
    val hashMode = when (requestedHashMode) {
        "auto", CsqttConstants.VkAutoHash.MODE_AUTO_API -> CsqttConstants.VkAutoHash.MODE_AUTO_API
        CsqttConstants.VkAutoHash.MODE_AUTO_JS -> CsqttConstants.VkAutoHash.MODE_AUTO_JS
        else -> CsqttConstants.VkAutoHash.MODE_MANUAL
    }
    return when {
        authMode == CsqttConstants.VkAuth.MODE_AUTO_JS ||
            hashMode == CsqttConstants.VkAutoHash.MODE_AUTO_JS ->
            VkModeSelection(
                authMode = CsqttConstants.VkAuth.MODE_AUTO_JS,
                hashMode = CsqttConstants.VkAutoHash.MODE_AUTO_JS,
            )
        else -> VkModeSelection(authMode = authMode, hashMode = hashMode)
    }
}

internal fun vkHashModeForAuthMode(
    requestedAuthMode: String,
    currentHashMode: String?,
    hasVkToken: Boolean,
): String = when (requestedAuthMode) {
    CsqttConstants.VkAuth.MODE_AUTO_JS -> CsqttConstants.VkAutoHash.MODE_AUTO_JS
    CsqttConstants.VkAuth.MODE_CALLS -> if (currentHashMode == CsqttConstants.VkAutoHash.MODE_AUTO_JS) {
        if (hasVkToken) CsqttConstants.VkAutoHash.MODE_AUTO_API else CsqttConstants.VkAutoHash.MODE_MANUAL
    } else {
        normalizeVkModeSelection(requestedAuthMode, currentHashMode, hasVkToken).hashMode
    }
    else -> normalizeVkModeSelection(requestedAuthMode, currentHashMode, hasVkToken).hashMode
}

internal fun vkAuthModeForHashMode(requestedHashMode: String, currentAuthMode: String?): String =
    when (requestedHashMode) {
        CsqttConstants.VkAutoHash.MODE_AUTO_JS -> CsqttConstants.VkAuth.MODE_AUTO_JS
        CsqttConstants.VkAutoHash.MODE_AUTO_API -> CsqttConstants.VkAuth.MODE_CALLS
        else -> if (currentAuthMode == CsqttConstants.VkAuth.MODE_AUTO_JS) {
            CsqttConstants.VkAuth.MODE_CALLS
        } else {
            normalizeVkModeSelection(currentAuthMode, requestedHashMode, false).authMode
        }
    }

internal fun shouldReplaceUnavailableVkHash(hashMode: String): Boolean =
    hashMode != CsqttConstants.VkAutoHash.MODE_MANUAL

internal fun shouldConfirmAutoJsMode(
    currentMode: String,
    requestedMode: String,
    warningAcknowledged: Boolean,
): Boolean =
    !warningAcknowledged &&
        currentMode != CsqttConstants.VkAuth.MODE_AUTO_JS &&
        requestedMode == CsqttConstants.VkAuth.MODE_AUTO_JS

/**
 * Hash mode of a profile that never had an explicit mode selection. A profile without its
 * own hashes inherits the VK token stored on this device and works in auto mode, so adding
 * a new server does not ask for VK binding again (one VK login covers every profile slot).
 *
 * The inherited mode is «Авто ВК» (auto_js). VK currently refuses anonymous joins of calls
 * created through the API (error 960 "Call requires auth: anonymous calls are disabled"),
 * so the auto_api pairing — app creates the calls, the native client joins them anonymously
 * via the VK Calls API — can no longer obtain TURN credentials and the tunnel dies during
 * VK authentication. auto_js replays the browser chain with the user's own session
 * (getCallToken → OK Calls → vchat.startConversation) and keeps working.
 */
internal fun defaultVkHashModeForProfile(
    storedMode: String?,
    storedHashes: String?,
    hasStoredVkToken: Boolean,
): String = when (storedMode) {
    "auto", CsqttConstants.VkAutoHash.MODE_AUTO_API ->
        CsqttConstants.VkAutoHash.MODE_AUTO_API
    CsqttConstants.VkAutoHash.MODE_AUTO_JS ->
        CsqttConstants.VkAutoHash.MODE_AUTO_JS
    null -> if (storedHashes.isNullOrBlank() && hasStoredVkToken) {
        CsqttConstants.VkAutoHash.MODE_AUTO_JS
    } else {
        CsqttConstants.VkAutoHash.MODE_MANUAL
    }
    else -> CsqttConstants.VkAutoHash.MODE_MANUAL
}

/**
 * Auth (work) mode of a profile that never had an explicit selection. It follows the
 * effective hash-mode default: a profile inheriting the device VK token runs «Авто ВК»
 * (auto_js — the same pairing the UI stores when the user picks «Авто ВК»), everyone else
 * keeps the classic «Авто» (vkcalls) pairing. A stored selection is always respected.
 */
internal fun defaultVkAuthModeForProfile(
    storedAuthMode: String?,
    hashMode: String,
): String = when (storedAuthMode) {
    CsqttConstants.VkAuth.MODE_CAPTCHA -> CsqttConstants.VkAuth.MODE_CAPTCHA
    CsqttConstants.VkAuth.MODE_AUTO_JS -> CsqttConstants.VkAuth.MODE_AUTO_JS
    null -> if (hashMode == CsqttConstants.VkAutoHash.MODE_AUTO_JS) {
        CsqttConstants.VkAuth.MODE_AUTO_JS
    } else {
        CsqttConstants.VkAuth.MODE_CALLS
    }
    else -> CsqttConstants.VkAuth.MODE_CALLS
}
