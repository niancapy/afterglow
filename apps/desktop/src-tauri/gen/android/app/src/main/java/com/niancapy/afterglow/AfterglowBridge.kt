package com.niancapy.afterglow

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import androidx.annotation.Keep
import java.io.File
import java.security.KeyStore
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

@Keep
class AfterglowBridge(private val context: Context) {
  fun openExternalUrl(url: String) {
    context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)))
  }

  private val alias = "${context.packageName}.weread"
  private val aad = "$alias:v1".toByteArray()

  private fun secretFile(name: String): AtomicFile {
    require(name == "weread")
    return AtomicFile(File(context.noBackupFilesDir, "weread.v1"))
  }

  private fun keyStore() = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }

  private fun generateKey(): SecretKey {
    val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
    generator.init(
      KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
        .setKeySize(256)
        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
        .build()
    )
    return generator.generateKey()
  }

  fun saveSecret(name: String, value: String) {
    val file = secretFile(name)
    val cipher = Cipher.getInstance("AES/GCM/NoPadding")
    val store = keyStore()
    try {
      val key = if (store.containsAlias(alias)) store.getKey(alias, null) else generateKey()
      cipher.init(Cipher.ENCRYPT_MODE, key)
    } catch (_: KeyPermanentlyInvalidatedException) {
      cipher.init(Cipher.ENCRYPT_MODE, generateKey())
    }
    check(cipher.iv.size == 12)
    cipher.updateAAD(aad)
    val record = byteArrayOf(1) + cipher.iv + cipher.doFinal(value.toByteArray())
    val output = file.startWrite()
    try {
      output.write(record)
      output.fd.sync()
      file.finishWrite(output)
    } catch (error: Exception) {
      file.failWrite(output)
      throw error
    }
    check(file.readFully().contentEquals(record))
  }

  // null 表示未配置，空串表示密文损坏。其余异常由 JNI 转为固定错误码。
  fun readSecret(name: String): String? {
    val file = secretFile(name)
    if (!file.baseFile.exists() && !File("${file.baseFile}.bak").exists()) return null
    val record = file.openRead().use {
      if (it.channel.size() !in 30L..1090L) return ""
      it.readBytes()
    }
    if (record[0] != 1.toByte()) return ""
    val store = keyStore()
    if (!store.containsAlias(alias)) return ""
    return try {
      val cipher = Cipher.getInstance("AES/GCM/NoPadding")
      cipher.init(Cipher.DECRYPT_MODE, store.getKey(alias, null), GCMParameterSpec(128, record, 1, 12))
      cipher.updateAAD(aad)
      cipher.doFinal(record, 13, record.size - 13).toString(Charsets.UTF_8)
    } catch (_: AEADBadTagException) {
      ""
    } catch (_: KeyPermanentlyInvalidatedException) {
      ""
    }
  }

  fun clearSecret(name: String) {
    val file = secretFile(name)
    val store = keyStore()
    if (store.containsAlias(alias)) store.deleteEntry(alias)
    file.delete()
    check(!file.baseFile.exists() && !File("${file.baseFile}.bak").exists())
  }
}
