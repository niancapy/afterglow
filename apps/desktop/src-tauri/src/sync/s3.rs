use super::*;
use aws_sigv4::{
    http_request::{
        PayloadChecksumKind, PercentEncodingMode, SignableBody, SignableRequest, SigningSettings,
        UriPathNormalizationMode, sign,
    },
    sign::v4,
};
use reqwest::header::HeaderMap;

pub(super) fn signed(
    method: &str,
    url: &Url,
    headers: &HeaderMap,
    body: &[u8],
    region: &str,
    access: &str,
    secret: &str,
) -> Result<HeaderMap> {
    let identity = aws_credential_types::Credentials::new(access, secret, None, None, "Afterglow").into();
    let mut settings = SigningSettings::default();
    settings.payload_checksum_kind = PayloadChecksumKind::XAmzSha256;
    settings.percent_encoding_mode = PercentEncodingMode::Single;
    settings.uri_path_normalization_mode = UriPathNormalizationMode::Disabled;
    let params = v4::SigningParams::builder()
        .identity(&identity)
        .region(region)
        .name("s3")
        .time(std::time::SystemTime::now())
        .settings(settings)
        .build()
        .map_err(|_| "S3 签名配置无效")?
        .into();
    let request = SignableRequest::new(
        method,
        url.as_str(),
        headers
            .iter()
            .map(|(key, val)| (key.as_str(), val.to_str().unwrap_or(""))),
        SignableBody::Bytes(body),
    )
    .map_err(|_| "S3 请求无效")?;
    let (signed, _) = sign(request, &params).map_err(|_| "S3 签名失败")?.into_parts();
    let mut output = headers.clone();
    for (key, value) in signed.headers() {
        output.insert(
            reqwest::header::HeaderName::from_bytes(key.as_bytes()).map_err(|_| "签名头无效")?,
            value.parse().map_err(|_| "签名头无效")?,
        );
    }
    Ok(output)
}
