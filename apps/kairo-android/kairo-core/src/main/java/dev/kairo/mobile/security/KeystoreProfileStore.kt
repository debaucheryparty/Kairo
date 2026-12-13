package dev.kairo.mobile.security

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import dev.kairo.mobile.data.CloudAccountListWrapper
import dev.kairo.mobile.data.CloudProviderAccount
import dev.kairo.mobile.data.HostProfile
import dev.kairo.mobile.data.HostProfileListWrapper
import dev.kairo.mobile.data.cloudAccountJson
import dev.kairo.mobile.data.hostProfileJson
import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

class KeystoreProfileStore(context: Context) {
    internal val appContext: Context = context.applicationContext
    private val storeFile = File(context.filesDir, PROFILE_FILE_NAME)
    private val cloudStoreFile = File(context.filesDir, CLOUD_ACCOUNTS_FILE_NAME)
    private val writeLock = Any()

    fun loadProfiles(): List<HostProfile> = synchronized(writeLock) {
        loadEncrypted(storeFile) { plaintext ->
            hostProfileJson.decodeFromString(HostProfileListWrapper.serializer(), plaintext).profiles
        } ?: emptyList()
    }

    fun saveProfiles(profiles: List<HostProfile>) {
        synchronized(writeLock) {
            val payload = hostProfileJson
                .encodeToString(HostProfileListWrapper.serializer(), HostProfileListWrapper(profiles))
                .encodeToByteArray()
            writeAtomic(storeFile, encrypt(payload))
        }
    }

    fun upsertProfile(profile: HostProfile) {
        synchronized(writeLock) {
            val profiles = loadProfiles()
            val index = profiles.indexOfFirst { it.id == profile.id }
            val updated = if (index >= 0) {
                profiles.toMutableList().apply { this[index] = profile }
            } else {
                profiles + profile
            }
            saveProfiles(updated)
        }
    }

    fun deleteProfile(id: String) {
        synchronized(writeLock) {
            val profiles = loadProfiles()
            val remaining = profiles.filterNot { it.id == id }
            if (remaining.size != profiles.size) {
                saveProfiles(remaining)
            }
        }
    }

    fun updatePinnedApps(profileId: String, appIds: List<String>) {
        synchronized(writeLock) {
            val profiles = loadProfiles()
            val index = profiles.indexOfFirst { it.id == profileId }
            if (index < 0) return
            val updated = profiles.toMutableList().apply {
                this[index] = this[index].copy(pinnedApps = appIds)
            }
            saveProfiles(updated)
        }
    }

    fun loadCloudAccounts(): List<CloudProviderAccount> = synchronized(writeLock) {
        loadEncrypted(cloudStoreFile) { plaintext ->
            cloudAccountJson.decodeFromString(CloudAccountListWrapper.serializer(), plaintext).accounts
        } ?: emptyList()
    }

    fun saveCloudAccounts(accounts: List<CloudProviderAccount>) {
        synchronized(writeLock) {
            val payload = cloudAccountJson
                .encodeToString(CloudAccountListWrapper.serializer(), CloudAccountListWrapper(accounts))
                .encodeToByteArray()
            writeAtomic(cloudStoreFile, encrypt(payload))
        }
    }

    fun upsertCloudAccount(account: CloudProviderAccount) {
        synchronized(writeLock) {
            val existing = loadCloudAccounts()
            val index = existing.indexOfFirst { it.id == account.id || it.kind == account.kind && it.baseUrl == account.baseUrl }
            val updated = if (index >= 0) {
                existing.toMutableList().apply { this[index] = account.copy(id = existing[index].id) }
            } else {
                existing + account
            }
            saveCloudAccounts(updated)
        }
    }

    fun deleteCloudAccount(id: String) {
        synchronized(writeLock) {
            val existing = loadCloudAccounts()
            val remaining = existing.filterNot { it.id == id }
            if (remaining.size != existing.size) {
                saveCloudAccounts(remaining)
            }
        }
    }

    private inline fun <T> loadEncrypted(file: File, decode: (String) -> T): T? {
        val stored = file.takeIf { it.exists() }?.readBytes() ?: return null
        // A cleared or invalidated Keystore key makes the stored bytes unrecoverable.
        val plaintext = runCatching { decrypt(stored) }.getOrNull() ?: return null
        return runCatching { decode(plaintext.decodeToString()) }.getOrNull()
    }

    private fun encrypt(plaintext: ByteArray): ByteArray {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, secretKey())
        return cipher.iv + cipher.doFinal(plaintext)
    }

    private fun decrypt(stored: ByteArray): ByteArray {
        require(stored.size > GCM_IV_BYTES) { "encrypted profile store is truncated" }
        val iv = stored.copyOfRange(0, GCM_IV_BYTES)
        val ciphertext = stored.copyOfRange(GCM_IV_BYTES, stored.size)
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.DECRYPT_MODE, secretKey(), GCMParameterSpec(GCM_TAG_BITS, iv))
        return cipher.doFinal(ciphertext)
    }

    private fun secretKey(): SecretKey {
        val keyStore = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
        val existing = keyStore.getEntry(KEY_ALIAS, null) as? KeyStore.SecretKeyEntry
        if (existing != null) return existing.secretKey

        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        generator.init(
            KeyGenParameterSpec.Builder(
                KEY_ALIAS,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return generator.generateKey()
    }

    private fun writeAtomic(target: File, bytes: ByteArray) {
        val temp = File(target.parentFile, "${target.name}.tmp")
        temp.writeBytes(bytes)
        Files.move(
            temp.toPath(),
            target.toPath(),
            StandardCopyOption.REPLACE_EXISTING,
            StandardCopyOption.ATOMIC_MOVE,
        )
    }

    private companion object {
        const val ANDROID_KEYSTORE = "AndroidKeyStore"
        const val KEY_ALIAS = "kairo_profiles_aes_v1"
        const val PROFILE_FILE_NAME = "kairo_profiles.enc"
        const val CLOUD_ACCOUNTS_FILE_NAME = "kairo_cloud_accounts.enc"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val GCM_IV_BYTES = 12
        const val GCM_TAG_BITS = 128
    }
}
